#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
sdk=${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}
keystore=${HARMOU_SIGNING_KEY:?Set HARMOU_SIGNING_KEY to the existing Harmou PKCS12 keystore}
password_file=${HARMOU_SIGNING_PASSWORD_FILE:?Set HARMOU_SIGNING_PASSWORD_FILE to a private passphrase file}
tools=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
output="$root/build/rust-android"
key_alias=harmou-preview
expected=$(<"$root/rust/android/signing-cert.sha256")

if [[ ! -r "$keystore" || ! -s "$password_file" ]]; then
    printf 'The existing keystore and its passphrase must be readable. No replacement key will be created.\n' >&2
    exit 1
fi
actual=$(keytool -exportcert -storetype PKCS12 -keystore "$keystore" -alias "$key_alias" \
    -storepass:file "$password_file" | sha256sum | cut -d' ' -f1)
if [[ "$actual" != "$expected" ]]; then
    printf 'Signing certificate mismatch. Expected %s; got %s.\n' "$expected" "$actual" >&2
    exit 1
fi

umask 077
stage=$(mktemp -d "$output/sign.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
signed="$stage/harmou.apk"
"$tools/apksigner" sign --ks "$keystore" --ks-type PKCS12 --ks-key-alias "$key_alias" \
    --ks-pass "file:$password_file" \
    --out "$signed" "$output/aligned.apk"
report=$("$tools/apksigner" verify --verbose --print-certs "$signed")
printf '%s\n' "$report"
actual=$(sed -n 's/^Signer #1 certificate SHA-256 digest: //p' <<<"$report")
if [[ "$actual" != "$expected" ]]; then
    printf 'Signed APK certificate mismatch.\n' >&2
    exit 1
fi
"$tools/zipalign" -c -P 16 4 "$signed"
"$tools/aapt2" dump badging "$signed"

code=$(sed -n 's/.*android:versionCode="\([0-9]*\)".*/\1/p' "$root/rust/android/AndroidManifest.xml")
apk="$output/harmou-0.1-arm64-r$code.apk"
mv -- "$signed" "$apk"
printf 'Signed APK: %s\n' "$apk"
