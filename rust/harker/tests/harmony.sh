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
# How far init comes. It starts the rest.
printf '\n== init\n'
# In a room of its own for processes, so that nothing of it stays behind.
(cd "$root" && sudo timeout -s KILL 30 unshare --pid --fork --kill-child=KILL --mount-proc setpriv --reuid "$(id -u)" --regid "$(id -g)" --clear-groups env -i PATH=/usr/bin:/system/bin:/vendor/bin strace -f -qq -o "$root/../init.strace" -s 120 "$harker" "$root" /system/bin/init init 2>&1 | grep -v "HiLogBase: Can't connect" | head -n 60 | cut -c1-300)
wc -l "$root/../init.strace"
echo "-- programs"; grep -o 'execve(.*' "$root/../init.strace" | cut -c1-260 | head -n 60
echo "-- what failed most"; grep -v -- '--- SIG\|rt_sigreturn' "$root/../init.strace" | grep ' = -1 ' | sed -E 's/^[0-9]+ +//; s/0x[0-9a-f]+/X/g' | sort | uniq -c | sort -rn | head -n 90 | cut -c1-230
echo "-- the end"; grep -v -- '--- SIGSYS\|rt_sigreturn' "$root/../init.strace" | tail -n 70 | cut -c1-230
printf '\n== kmsg\n'; head -n 150 "$root/../kmsg.log" | cut -c1-300
exit $failed
