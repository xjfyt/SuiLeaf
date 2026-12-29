#!/bin/sh
set -eu

# This build phase runs once for each SDK. The app has no network dependency at runtime.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
root="$(CDPATH= cd -- "$SRCROOT/../.." && pwd)"
cd "$root"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
case "$CONFIGURATION" in
    Release) profile=release; flag=--release ;;
    Debug) profile=debug; flag= ;;
    *) echo "error: Unsupported Xcode configuration $CONFIGURATION"; exit 1 ;;
esac

# Xcode's simulator SDK settings must not leak into the macOS build-script compiler.
unset SDKROOT CFLAGS CXXFLAGS LDFLAGS
set --
for arch in $ARCHS; do
    case "$PLATFORM_NAME/$arch" in
        iphoneos/arm64) triple=aarch64-apple-ios ;;
        iphonesimulator/arm64) triple=aarch64-apple-ios-sim ;;
        iphonesimulator/x86_64) triple=x86_64-apple-ios ;;
        *) echo "error: Unsupported Rust target $PLATFORM_NAME/$arch"; exit 1 ;;
    esac
    cargo build --locked -p suileaf-bridge --target "$triple" $flag
    set -- "$@" "$CARGO_TARGET_DIR/$triple/$profile/libsuileaf_bridge.a"
done
out="$BUILT_PRODUCTS_DIR/libsuileaf_bridge.a"
if [ "$#" -eq 1 ]; then
    cp "$1" "$out"
else
    xcrun lipo -create "$@" -output "$out"
fi
