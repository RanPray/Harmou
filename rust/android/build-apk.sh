#!/usr/bin/env bash
set -euo pipefail
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
sdk=${ANDROID_HOME:?`ANDROID_HOME` must point to the Android SDK}
ndk=${ANDROID_NDK_HOME:-$(find "$sdk/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)}
tools=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
platform=$(find "$sdk/platforms" -name android.jar | sort -V | tail -1)
host_tag=linux-x86_64
if [[ $(uname -s) == Darwin ]]; then host_tag=darwin-x86_64; fi
linker="$ndk/toolchains/llvm/prebuilt/$host_tag/bin/aarch64-linux-android31-clang"
[[ -x "$linker" && -x "$tools/aapt2" && -x "$tools/apksigner" && -f "$platform" ]]

out="$root/build/rust-android"
mkdir -p "$out/lib/arm64-v8a"
export CARGO_TARGET_DIR="$out/cargo"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$linker"
cargo build --locked --manifest-path "$root/rust/Cargo.toml" --release --package harmou-android --target aarch64-linux-android
cp "$CARGO_TARGET_DIR/aarch64-linux-android/release/libharmou_android.so" "$out/lib/arm64-v8a/"

android="$root/rust/android"
"$tools/aapt2" compile --dir "$android/res" -o "$out/resources.zip"
"$tools/aapt2" link -o "$out/unsigned.apk" -I "$platform" --manifest "$android/AndroidManifest.xml" "$out/resources.zip"
(cd "$out" && zip -q unsigned.apk lib/arm64-v8a/libharmou_android.so)
"$tools/zipalign" -f -P 16 4 "$out/unsigned.apk" "$out/aligned.apk"

signing_key="$out/preview.jks"
if [[ ! -f "$signing_key" ]]; then
    keytool -genkeypair -keystore "$signing_key" -storepass android -keypass android \
        -alias harmou-preview -keyalg RSA -keysize 2048 -validity 10000 -dname 'CN=Harmou Preview'
fi
apk="$out/harmou-0.1-arm64-rust-preview-r3.apk"
"$tools/apksigner" sign --ks "$signing_key" --ks-pass pass:android --key-pass pass:android --out "$apk" "$out/aligned.apk"
"$tools/apksigner" verify --verbose "$apk"
"$tools/aapt2" dump badging "$apk"
