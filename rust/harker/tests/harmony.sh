#!/usr/bin/env bash
# What HarmonyOS' own programs do in Harker so far: harmony.sh HARKER ROOT. Only the shell has to work yet.
set -uo pipefail
harker=$(realpath "$1") root=$(realpath "$2")
ls -l "$root"
mkdir -p "$root"/{data,dev,tmp}
try() { printf '\n$ %s\n' "$*"; timeout 20 env -i PATH=/system/bin:/vendor/bin HOME=/data "$harker" "$root" "$@" 2>&1 | grep -v "HiLogBase: Can't connect" | head -30 | cut -c1-300; local s=${PIPESTATUS[0]}; echo "-> $s"; return "$s"; }
failed=0
try /system/bin/sh sh -c 'echo "HarmonyOS shell, user $(id -u)"; pwd; uname -m; ls / | head -n 30' || failed=1
try /system/bin/sh sh -c 'head -n 5 /system/etc/param/ohos.para; ls -l /system/bin | head -n 5; ps -ef | head -n 3'
for p in toybox param hilog hdc bm aa; do [[ -e "$root/system/bin/$p" ]] && try "/system/bin/$p" "$p" --help; done
# What the first services need, for the next steps.
for p in init samgr sa_main hilogd; do
  f="$root/system/bin/$p"; [[ -e "$f" ]] || continue
  printf '\n== %s: ' "$p"; file -b "$f" | cut -c1-120; try "/system/bin/$p" "$p"
done
head -c 1500 "$root/system/etc/init.cfg"
printf '\n== kmsg\n'; head -n 60 "$root/../kmsg.log" | cut -c1-300
exit $failed
