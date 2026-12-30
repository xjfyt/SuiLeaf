#!/bin/sh
# 在隔离的 Linux 容器中生成 Windows x64 GNU 版。交叉编译不包含 Windows 运行验证。
# 操作顺序：cargo fetch --locked，然后 scripts/windows-cross.sh [--debug|--release]。
# --prepare 只准备无项目源码的工具镜像。--check 只做 Windows 目标的编译检查。
set -eu
umask 077
cd "$(dirname "$0")/.."
root=$(pwd -P)
image=suileaf-windows-cross:1.100.1-bookworm
usage() {
    echo "用法：$0 [--prepare|--check|--debug|--release]"
}
[ "$#" -le 1 ] || { usage >&2; exit 2; }
profile=debug
case ${1:-} in
  --help|-h) usage; exit 0 ;;
  --prepare) profile=prepare ;;
  --check) profile=check ;;
  --release) profile=release ;;
  --debug|'') ;;
  *) usage >&2; exit 2 ;;
esac

# 显式上下文优先于 DOCKER_HOST。固定本次构建的本地套接字。
endpoint=${DOCKER_HOST:-}
if [ -n "${DOCKER_CONTEXT:-}" ] || [ -z "$endpoint" ]; then
    endpoint=$(docker context inspect "$(docker context show)" --format '{{.Endpoints.docker.Host}}')
fi
case "$endpoint" in
    unix:///*) export DOCKER_HOST="$endpoint"; unset DOCKER_CONTEXT ;;
    *) echo "请使用本机 Docker Unix 套接字。" >&2; exit 1 ;;
esac
if [ "$(docker info --format '{{.OSType}}')" != linux ]; then
    echo "请使用 Linux 容器引擎。" >&2
    exit 1
fi

# 从标准输入传 Dockerfile，不发送仓库、笔记目录、Git 配置或凭据。
if ! docker image inspect "$image" >/dev/null 2>&1; then
docker build --tag "$image" - <<'DOCKERFILE'
FROM rust:1.100.1-bookworm
LABEL app.suileaf.role="windows-cross"
RUN rustup target add x86_64-pc-windows-gnu
RUN sed -i 's|http://deb.debian.org|https://deb.debian.org|g' /etc/apt/sources.list.d/debian.sources \
 && apt-get -o Acquire::Retries=3 -o Acquire::https::Timeout=18 update \
 && apt-get -o Acquire::Retries=3 -o Acquire::https::Timeout=18 install --no-install-recommends -y gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix nasm python3 \
 && rm -rf /var/lib/apt/lists/*
DOCKERFILE
fi
if [ "$(docker image inspect --format '{{index .Config.Labels "app.suileaf.role"}}' "$image")" != windows-cross ]; then
    echo "工具镜像与岁笺的构建配置不符" >&2
    exit 1
fi
[ "$profile" != prepare ] || exit 0

# 共享 Linux 脚本的锁定、离线依赖目录，拒绝将工作区外的路径作为构建输出。
for path in Cargo.toml Cargo.lock crates third_party third_party/plinth third_party/plinth/Cargo.toml third_party/plinth/crates \
    assets assets/emoji.tsv scripts scripts/desktop_icons.py \
    packaging packaging/assets packaging/assets/suileaf.svg target target/windows-cross target/container-vendor dist; do
    if [ -L "$path" ]; then
        echo "不支持符号链接路径 $path" >&2
        exit 1
    fi
done
for path in assets/emoji.tsv scripts/desktop_icons.py packaging/assets/suileaf.svg; do
    if [ ! -f "$path" ]; then
        echo "桌面编译需要普通文件 $path" >&2
        exit 1
    fi
done
scripts/linux-container.sh --vendor-only
# OpenSSL 的临时文件和 Cargo 中间产物留在区分大小写的容器卷内。
identity="$(id -u):$(id -g)"
key=$(python3 -c 'import hashlib,sys;print(hashlib.sha256(sys.argv[1].encode()).hexdigest()[:12])' "$root:$identity")
volume="suileaf-windows-x64-$key"
if ! docker volume inspect "$volume" >/dev/null 2>&1; then
    docker volume create --label "suileaf.owner=$key" --label app.suileaf.role=windows-cross "$volume" >/dev/null
fi
if [ "$(docker volume inspect --format '{{index .Labels "suileaf.owner"}}' "$volume")" != "$key" ]; then
    echo "构建卷与当前仓库不匹配" >&2
    exit 1
fi
echo "Windows 编译缓存卷 $volume"
docker run --rm --pull=never --network=none --cap-drop=ALL --cap-add=CHOWN --read-only \
    --mount "type=volume,src=$volume,dst=/out" "$image" chown "$identity" /out

mkdir -p target/windows-cross
out=$(mktemp -d "$root/target/windows-cross/bin.XXXXXXXX")
docker run --rm --pull=never --network=none --cpus=2 --memory=5g --pids-limit=384 \
    --cap-drop=ALL --security-opt=no-new-privileges --read-only \
    --tmpfs /tmp:rw,exec,nosuid,nodev,mode=1777,size=1g \
    --user "$identity" --workdir /work \
    --mount "type=bind,src=$root/Cargo.toml,dst=/work/Cargo.toml,readonly" \
    --mount "type=bind,src=$root/Cargo.lock,dst=/work/Cargo.lock,readonly" \
    --mount "type=bind,src=$root/crates,dst=/work/crates,readonly" \
    --mount "type=bind,src=$root/third_party/plinth,dst=/work/third_party/plinth,readonly" \
    --mount "type=bind,src=$root/assets/emoji.tsv,dst=/work/assets/emoji.tsv,readonly" \
    --mount "type=bind,src=$root/scripts/desktop_icons.py,dst=/work/scripts/desktop_icons.py,readonly" \
    --mount "type=bind,src=$root/packaging/assets/suileaf.svg,dst=/work/packaging/assets/suileaf.svg,readonly" \
    --mount "type=bind,src=$root/target/container-vendor,dst=/vendor,readonly" \
    --mount "type=volume,src=$volume,dst=/out" \
    --mount "type=bind,src=$out,dst=/export" \
    -e RUSTUP_TOOLCHAIN=1.100.1 -e CARGO_NET_OFFLINE=true \
    -e CARGO_HOME=/tmp/cargo -e HOME=/tmp -e CARGO_TARGET_DIR=/out \
    -e CARGO_BUILD_JOBS=2 -e CARGO_INCREMENTAL=0 -e CARGO_PROFILE_DEV_DEBUG=0 \
    -e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    -e WINDRES=x86_64-w64-mingw32-windres -e SUILEAF_ICON_PYTHON=python3 \
    -e CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
    -e CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
    -e AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
    -e RANLIB_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ranlib \
    -e PROFILE="$profile" "$image" sh -ec '
        target=x86_64-pc-windows-gnu
        if [ "$PROFILE" = check ]; then
            exec cargo --config /vendor/config.toml check --frozen --target "$target" --workspace --all-targets
        fi
        set -- build --frozen --target "$target" -p suileaf-desktop -p suileaf-cli --bin suileaf --bin suileaf-cli
        if [ "$PROFILE" = release ]; then set -- "$@" --release; fi
        cargo --config /vendor/config.toml "$@"
        # 检查两个程序的 PE 架构与运行库。仅桌面程序需要内嵌图标资源。
        for name in suileaf.exe suileaf-cli.exe; do
            exe="/out/$target/$PROFILE/$name"
            x86_64-w64-mingw32-objdump -f "$exe" | grep "file format pei-x86-64"
            if [ "$name" = suileaf.exe ]; then
                x86_64-w64-mingw32-objdump -h "$exe" | grep -E "[[:space:]]\.rsrc[[:space:]]"
            fi
            imports=$(x86_64-w64-mingw32-objdump -p "$exe" | grep "DLL Name:")
            printf "%s\n" "$imports"
            if printf "%s\n" "$imports" | grep -Ei "DLL Name: lib(gcc|winpthread|stdc|crypto|ssl|sqlite)"; then
                echo "检测到外部运行库，请先处理依赖" >&2
                exit 1
            fi
            cp "$exe" "/export/$name"
        done
    '
[ "$profile" != check ] || exit 0

# 独占新目录，复用本机打包脚本的文件清单、图标和校验和。
mkdir -p dist
dest=$(mktemp -d "$root/dist/windows-x64.XXXXXXXX")
python3 -B - "$out/suileaf.exe" "$dest" "$profile" <<'PYTHON'
from pathlib import Path
import json
import re
import subprocess
import sys

sys.path.insert(0, "scripts")
from package_desktop import package

exe = Path(sys.argv[1])
cli = exe.with_name("suileaf-cli.exe")
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--frozen", "--format-version", "1", "--no-deps"]
))
version = next(p["version"] for p in metadata["packages"] if p["name"] == "suileaf-desktop")
if not re.fullmatch(r"[0-9A-Za-z.+-]+", version):
    raise SystemExit("无法确认桌面端版本")
suffix = "-debug" if sys.argv[3] == "debug" else ""
name = f"SuiLeaf-{version}-x86_64-pc-windows-gnu{suffix}"
print(package(exe, cli, "windows", version, name, Path(sys.argv[2])))
PYTHON
