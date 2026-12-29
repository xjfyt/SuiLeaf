#!/usr/bin/env bash
# Called by Gradle for arm64 Android API 30+.
set -euo pipefail
cd "$(dirname "$0")/../.."
profile=${1:?expected debug or release}
output=${2:?expected output directory}
case "$profile" in
  debug) flags=() ;;
  release) flags=(--release) ;;
  *) echo "无效的构建配置" >&2; exit 2 ;;
esac

sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
ndk=${ANDROID_NDK_HOME:-"$sdk/ndk/27.2.12479018"}
case "$(uname -s)" in
  Darwin) host=darwin-x86_64 ;;
  Linux) host=linux-x86_64 ;;
  *) echo "请在 macOS 或 Linux 上运行 Android 原生构建" >&2; exit 2 ;;
esac
bin="$ndk/toolchains/llvm/prebuilt/$host/bin"
if [[ ! -x "$bin/aarch64-linux-android30-clang" ]]; then
    echo "未找到 Android NDK。请将 ANDROID_NDK_HOME 指向完整的 NDK r27c 或更新版本。" >&2
    exit 2
fi
export ANDROID_NDK_HOME="$ndk" ANDROID_NDK_ROOT="$ndk"
export PATH="$bin:$PATH"
export CC_aarch64_linux_android="$bin/aarch64-linux-android30-clang"
export CXX_aarch64_linux_android="$bin/aarch64-linux-android30-clang++"
export AR_aarch64_linux_android="$bin/llvm-ar"
export RANLIB_aarch64_linux_android="$bin/llvm-ranlib"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="${CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
target_dir=${CARGO_TARGET_DIR:-"$PWD/target"}
# macOS ships bash 3, where an empty array is unbound under nounset.
cargo build --locked --target-dir "$target_dir" -p suileaf-bridge --target aarch64-linux-android ${flags[@]+"${flags[@]}"}
mkdir -p "$output/arm64-v8a"
cp "$target_dir/aarch64-linux-android/$profile/libsuileaf_bridge.so" "$output/arm64-v8a/libsuileaf_bridge.so"
