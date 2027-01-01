#!/usr/bin/env bash
# What HarmonyOS' own programs do in Harker so far: harmony.sh HARKER ROOT. Only the shell has to work yet.
set -uo pipefail
harker=$(realpath "$1") root=$(realpath "$2")
ls "$root"; ls -l "$root/lib" "$root/system/lib/ld-musl-aarch64.so.1" "$root/system/bin/sh" | head
mkdir -p "$root"/{data,dev,tmp}
try() { printf '\n$ %s\n' "$*"; env -i PATH=/system/bin:/vendor/bin HOME=/data timeout 20 "$harker" "$root" "$@" 2>&1 | head -20; local s=${PIPESTATUS[0]}; echo "-> $s"; return "$s"; }
failed=0
try /system/bin/sh sh -c 'echo "HarmonyOS shell, user $(id -u)"; pwd; uname -m; ls / | head -n 30' || failed=1
try /system/bin/sh sh -c 'head -n 5 /system/etc/param/ohos.para'
for p in toybox param hilog hdc bm aa; do [[ -e "$root/system/bin/$p" ]] && try "/system/bin/$p" "$p" --help; done
exit $failed
