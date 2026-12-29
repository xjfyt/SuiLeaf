#!/usr/bin/env bash
# 在本机 Linux 容器中离线验证。只读挂载代码和锁定依赖，不挂主目录、Git 配置或 Docker 套接字。
# 首次运行前执行 cargo fetch --locked；也可先用 --fetch 通过本机 Folio 解析依赖。
set -euo pipefail
umask 077
root="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$root"
toolchain=1.100.1
platform=linux/arm64
image="suileaf-validation:rust-$toolchain-bookworm-emoji"
purpose=io.github.xjfyt.suileaf.purpose=linux-validation
vendor="$root/target/container-vendor"
action="${1:---debug}"
if (( $# > 1 )); then echo '参数过多，请使用 --help' >&2; exit 2; fi

local_engine() {
  # Docker 显式上下文优先于 DOCKER_HOST，校验后将本次调用固定到同一本地套接字。
  local endpoint="${DOCKER_HOST:-}" daemon
  if [[ -n "${DOCKER_CONTEXT:-}" || -z "$endpoint" ]]; then
    endpoint="$(docker context inspect "$(docker context show)" --format '{{.Endpoints.docker.Host}}')"
  fi
  if [[ "$endpoint" != unix:///* ]]; then
    echo '请使用本机 Docker Unix 套接字。' >&2
    exit 1
  fi
  unset DOCKER_CONTEXT
  export DOCKER_HOST="$endpoint"
  daemon="$(docker info --format '{{.OSType}}/{{.Architecture}}')"
  if [[ "$daemon" != linux/aarch64 && "$daemon" != linux/arm64 ]]; then
    echo '需要本机 Linux arm64 Docker 环境。' >&2
    exit 1
  fi
}

build_tools() {
  # 镜像构建输入只有 Dockerfile，无项目上下文。
  docker build --platform "$platform" --label "$purpose" --pull=false --tag "$image" - <<'DOCKERFILE'
FROM rust:1.100.1-bookworm
RUN sed -i 's|http://deb.debian.org|https://deb.debian.org|g' /etc/apt/sources.list.d/debian.sources \
 && apt-get -o Acquire::Retries=3 update \
 && apt-get -o Acquire::Retries=3 install -y --no-install-recommends \
    libfontconfig1-dev libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libxcb1-dev \
    fonts-noto-cjk fonts-noto-color-emoji python3 \
 && rm -rf /var/lib/apt/lists/*
DOCKERFILE
}

case "$action" in
  --help|-h)
    echo 'scripts/linux-container.sh [--image-only|--fetch|--vendor-only|--debug|--release]'
    echo '首次准备时指定 SUILEAF_FOLIO=/本地/Folio scripts/linux-container.sh --fetch'
    echo '项目测试与打包容器不联网。默认测试后生成调试包。'
    exit 0 ;;
  --image-only) local_engine; build_tools; exit 0 ;;
  --fetch)
    folio="$(cd "${SUILEAF_FOLIO:-../Folio}" && pwd -P)"
    git -C "$folio" rev-parse --is-inside-work-tree >/dev/null
    # 仅此命令在宿主下载 crates.io 依赖。私有仓固定重定向至本地 Git。
    uri="$(python3 -c 'import pathlib,sys;print(pathlib.Path(sys.argv[1]).as_uri())' "$folio")"
    GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="url.$uri.insteadOf" \
      GIT_CONFIG_VALUE_0=https://github.com/xjfyt/Folio.git \
      GIT_ALLOW_PROTOCOL=file GIT_TERMINAL_PROMPT=0 CARGO_NET_GIT_FETCH_WITH_CLI=true \
      cargo fetch --locked
    exit 0 ;;
  --vendor-only|--debug|--release) ;;
  *) echo "未知选项，请使用 --help" >&2; exit 2 ;;
esac

inputs=(Cargo.toml Cargo.lock crates assets/emoji.tsv packaging scripts/package_desktop.py scripts/desktop_icons.py
        skills/suileaf/SKILL.md skills/suileaf/agents/openai.yaml LICENSE NOTICE)
for path in "${inputs[@]}" assets scripts skills skills/suileaf skills/suileaf/agents target "$vendor" "$vendor"/{snapshot.lock,config.toml,crates,ready} dist; do
  if [[ -L "$path" ]]; then echo "不支持符号链接路径 $path" >&2; exit 1; fi
done
if [[ ! -f Cargo.lock ]]; then
  echo '需要本仓 Cargo.lock，target 和离线缓存必须是本地普通目录。' >&2
  exit 1
fi
mkdir -p target
if [[ ! -e "$vendor" ]]; then
  # 独占目录，最后写入完成标记。缓存不完整时保留现场，由调用方另存后重试。
  cargo fetch --locked --offline
  mkdir "$vendor"
  cp Cargo.lock "$vendor/snapshot.lock"
  cargo vendor --locked --offline --versioned-dirs "$vendor/crates" | \
    sed -E 's@^directory = ".*"$@directory = "/vendor/crates"@' >"$vendor/config.toml"
  grep -qx 'directory = "/vendor/crates"' "$vendor/config.toml"
  cmp -s Cargo.lock "$vendor/snapshot.lock"
  touch "$vendor/ready"
fi
if [[ ! -f "$vendor/ready" || ! -d "$vendor/crates" || ! -f "$vendor/config.toml" ]] || ! cmp -s Cargo.lock "$vendor/snapshot.lock"; then
  echo '缓存还在准备中、锁文件已变化或上次未完成。请检查 target/container-vendor，必要时将其移至新位置后重试。' >&2
  exit 1
fi
if [[ "$action" == --vendor-only ]]; then exit 0; fi
if [[ ! -f assets/emoji.tsv || ! -s assets/emoji.tsv ]]; then
  echo '桌面构建需要非空的 assets/emoji.tsv 表情清单。' >&2
  exit 1
fi

# 构建缓存独立于宿主 Cargo target。每个仓库、用户和平台有自己的 Docker 数据卷。
local_engine
if ! docker image inspect "$image" >/dev/null 2>&1; then build_tools; fi
if [[ "$(docker image inspect -f '{{index .Config.Labels "io.github.xjfyt.suileaf.purpose"}}' "$image")" != linux-validation ]]; then
  echo '工具镜像与岁笺的构建配置不符。' >&2
  exit 1
fi
identity="$(id -u):$(id -g)"
key="$(python3 -c 'import hashlib,sys;print(hashlib.sha256(sys.argv[1].encode()).hexdigest()[:12])' "$root:$identity")"
volume="suileaf-linux-arm64-$key"
run=(docker run --rm --pull=never --network none --cpus 3 --memory 5g --pids-limit 384 --label "$purpose" --platform "$platform" --security-opt no-new-privileges)
if ! docker volume inspect "$volume" >/dev/null 2>&1; then
  docker volume create --label "$purpose" --label "suileaf.owner=$key" "$volume" >/dev/null
fi
if [[ "$(docker volume inspect -f '{{index .Labels "suileaf.owner"}}' "$volume")" != "$key" ]]; then
  echo "缓存卷 $volume 不属于本仓，停止。" >&2
  exit 1
fi
echo "Linux 编译缓存卷 $volume"
run+=(--mount "type=volume,src=$volume,dst=/build")
"${run[@]}" --cap-drop ALL --cap-add CHOWN --read-only "$image" chown "$identity" /build
mkdir -p dist
out="$(mktemp -d "$root/dist/linux-arm64.XXXXXXXX")"
echo "Linux 打包目录 $out"
run+=(--user "$identity" --cap-drop ALL --read-only --workdir /src
  --tmpfs /tmp:rw,exec,nosuid,nodev,mode=1777,size=1024m
  --env HOME=/tmp --env CARGO_HOME=/tmp/cargo --env RUSTUP_TOOLCHAIN="$toolchain"
  --env CARGO_TARGET_DIR=/build/target --env CARGO_BUILD_JOBS=3
  --env CARGO_PROFILE_DEV_DEBUG=0 --env CARGO_PROFILE_TEST_DEBUG=0
  --env CARGO_INCREMENTAL=0 --env RUST_TEST_THREADS=2 --env CARGO_NET_OFFLINE=true
  --mount "type=bind,src=$vendor/crates,dst=/vendor/crates,readonly"
  --mount "type=bind,src=$vendor/config.toml,dst=/src/.cargo/config.toml,readonly"
  --mount "type=bind,src=$out,dst=/output")
for item in "${inputs[@]}"; do
  [[ -e "$item" ]] || continue
  run+=(--mount "type=bind,src=$root/$item,dst=/src/$item,readonly")
done
"${run[@]}" "$image" bash -eu -o pipefail -c '
  host="$(rustc -vV | sed -n "s/^host: //p")"
  [[ "$host" == aarch64-unknown-linux-gnu ]]
  cargo test --locked --offline --workspace --target "$host"
  args=(--offline --out-dir /output)
  if [[ "$1" == --debug ]]; then args+=(--debug); fi
  python3 -B scripts/package_desktop.py "${args[@]}"
  cd /output/SuiLeaf-*/
  sha256sum --check SHA256SUMS.txt
  tar -tzf ./*.tar.gz
  for exe in SuiLeaf/suileaf SuiLeaf/suileaf-cli; do
    ldd "$exe" | tee /tmp/libraries
    if grep -q "not found" /tmp/libraries; then exit 1; fi
  done
  SuiLeaf/suileaf-cli --help
' suileaf "$action"
