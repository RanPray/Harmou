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
printf '\n== init\n'; log="$root/../init.strace"
# In a room of its own for processes, so that nothing of it stays behind.
room() { sudo timeout -s KILL "$1" unshare --pid --fork --kill-child=KILL --mount-proc setpriv --reuid "$(id -u)" --regid "$(id -g)" --clear-groups env -i PATH=/usr/bin:/system/bin:/vendor/bin "${@:2}"; }
cat > "$root/../run.sh" <<'S'
cd "$2"; "$1" "$2" /system/bin/init init > /dev/null 2>&1 &
sleep 75
echo "-- what runs after 75 seconds"; ps -eo args --no-headers | sed "s#^harker [^ ]* ##" | grep -v '^ps \|^sed \|^sleep \|run.sh' | cut -c1-110 | sort | uniq -c | sort -rn
echo "-- memory"; free -m | head -n 2
timeout 15 "$1" "$2" /system/bin/hilog hilog -x > "$2/../hilog.txt" 2>&1; wc -l "$2/../hilog.txt"
S
room 110 bash "$root/../run.sh" "$harker" "$root" || true
short() { sed -E 's/<[0-9]>\[/\n[/g' "$root/../kmsg.log" | grep -av '^$\|Failed to change mode\|INFO\]\[init_service_manager\|Args size is wrong\|ServiceLaunch name' | cut -c1-260; }
echo "-- how services ended"; short | grep -a 'Child process' | sed 's/.*Child process //; s/(pid [0-9]*)//' | sort | uniq -c | sort -rn | head -n 70
echo "-- reached"; short | grep -ao 'key: bootevent[a-zA-Z._]*' | awk '!s[$0]++'
echo "-- what is logged most as wrong"; grep -aE ' [EF] [A-Z0-9]+/' "$root/../hilog.txt" | sed -E 's/^[0-9: .-]+ +[0-9]+ +[0-9]+ //; s/[0-9]{3,}/N/g' | cut -c1-200 | sort | uniq -c | sort -rn | head -n 170
echo "-- crashes"; grep -aE ' F [A-Z0-9]+/|Fault|DfxFaultLogger' "$root/../hilog.txt" | cut -c1-230 | head -n 40; ls "$root/data/log/faultlog/temp" "$root/data/log/faultlog/faultlogger" 2>/dev/null | head -n 50
for f in $(ls "$root"/data/log/faultlog/temp/cppcrash* 2>/dev/null | head -n 12); do echo "== $f"; grep -aE -A14 '^(Process name|Reason|Fault thread|LastFatal)' "$f" | cut -c1-190 | head -n 26; done
echo "-- traced"
# Once more, each call written down.
room 60 strace -f -qq -o "$log" -s 120 "$harker" "$root" /system/bin/init init 2>&1 | grep -v "HiLogBase: Can't connect" | head -n 30 | cut -c1-300
wc -l "$log"
echo "-- programs"; grep -o 'execve(.*' "$log" | cut -c1-260 | grep -v release/harker | awk '!seen[$0]++' | head -n 120
echo "-- what failed most"; grep -v -- '--- SIG\|rt_sigreturn' "$log" | grep ' = -1 ' | grep -v 'readlinkat\|lib64\|ENETDOWN' | sed -E 's/^[0-9]+ +//; s/0x[0-9a-f]{5,}/X/g' | sort | uniq -c | sort -rn | head -n 90 | cut -c1-230
echo "-- programs that ended badly"
# The last calls of each.
grep -E '(exit_group\([1-9]|SIG(SEGV|ABRT|ILL|BUS|TRAP) )' "$log" | awk '!seen[$1]++ {print $1}' | head -n 25 | while read -r p; do
    echo "-- $(grep "^$p " "$log" | grep -o 'execve("/[a-z_]*/.*' | grep -v /harker | tail -n 1 | cut -c1-120)"
    grep "^$p " "$log" | grep -v -- '--- SIGSYS\|rt_sigreturn\|readlinkat\|ENETDOWN\|munmap\|mprotect\|futex' | tail -n 14 | cut -c1-230
done
echo "-- the end"; grep -v -- '--- SIGSYS\|rt_sigreturn\|readlinkat\|ENETDOWN' "$log" | tail -n 25 | cut -c1-230
exit $failed
