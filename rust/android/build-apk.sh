#!/usr/bin/env bash
set -euo pipefail
case "${1:-}" in
    ""|--unsigned) ;;
    *) printf "Usage: %s [--unsigned]\n" "$0" >&2; exit 2 ;;
esac
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
sdk=${ANDROID_HOME:?`ANDROID_HOME` must point to the Android SDK}
ndk=${ANDROID_NDK_HOME:-$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)}
tools=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
platform=$(find "$sdk/platforms" -name android.jar | sort -V | tail -1)
host_tag=linux-x86_64
if [[ $(uname -s) == Darwin ]]; then host_tag=darwin-x86_64; fi
abi=${HARMOU_ABI:-arm64-v8a}
case "$abi" in
    arm64-v8a) target=aarch64-linux-android ;;
    # Only for the test in an emulator; Harker has no x86.
    x86_64) target=x86_64-linux-android ;;
    *) printf 'Unknown HARMOU_ABI %s\n' "$abi" >&2; exit 2 ;;
esac
linker="$ndk/toolchains/llvm/prebuilt/$host_tag/bin/${target}31-clang"
[[ -x "$linker" && -x "$tools/aapt2" && -f "$platform" ]]

out="$root/build/rust-android"
mkdir -p "$out"
# A new folder for each build, so that nothing of an earlier one gets into the APK.
stage=$(mktemp -d "$out/build.XXXXXXXX")
mkdir -p "$stage/lib/$abi"
export CARGO_TARGET_DIR="$out/cargo"
name=$(printf %s "$target" | tr 'a-z-' 'A-Z_')
export "CARGO_TARGET_${name}_LINKER=$linker"
# Phones with memory pages of 16 KB load only libraries aligned to them.
RUSTFLAGS="-Clink-arg=-Wl,-z,max-page-size=16384" cargo build --locked --manifest-path "$root/rust/Cargo.toml" \
    --release --package harmou-android --target "$target" ${HARMOU_FEATURES:+--features "$HARMOU_FEATURES"}
cp "$CARGO_TARGET_DIR/$target/release/libharmou_android.so" "$stage/lib/$abi/"
if [[ "$abi" == arm64-v8a ]]; then
    # A program of its own; Android unpacks and lets run only what is named like a library.
    (cd "$root/rust/harker/runtime" && cargo build --locked --release)
    cp "$CARGO_TARGET_DIR/aarch64-unknown-none-softfloat/release/harker" "$stage/lib/$abi/libharker.so"
fi
cargo run --quiet --locked --manifest-path "$root/rust/android/dex/Cargo.toml" -- "$stage/classes.dex"

android="$root/rust/android"
"$tools/aapt2" compile --dir "$android/res" -o "$stage/resources.zip"
"$tools/aapt2" link -o "$stage/unsigned.apk" -I "$platform" --manifest "$android/AndroidManifest.xml" "$stage/resources.zip"
# HarmonyOS' side of the drivers: a folder to lay over its "/", made by rust/drivers.
if [[ -n "${HARMOU_LAY:-}" ]]; then
    mkdir "$stage/assets" && tar -C "$HARMOU_LAY" --owner=0 --group=0 -cf "$stage/assets/lay.tar" .
    (cd "$stage" && zip -q unsigned.apk assets/lay.tar)
fi
(cd "$stage" && zip -q unsigned.apk classes.dex lib/"$abi"/*.so)
"$tools/zipalign" -f -P 16 4 "$stage/unsigned.apk" "$out/aligned.apk"

if [[ ${1:-} != --unsigned ]]; then
    bash "$android/sign-apk.sh"
fi
