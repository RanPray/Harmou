#!/usr/bin/env bash
# What HarmonyOS' own programs do in Harker so far: harmony.sh HARKER ROOT [WITHOUT_ANDROID MACHINE]. Only the shell has to work yet.
# With rust/drivers' without_android and harmou's example machine the screen is written to ROOT/../seen-*.ppm. TRACE=1 starts a second time and writes down each call.
set -uo pipefail
harker=$(realpath "$1") root=$(realpath "$2")
sudo mkdir -p /dev/input; sudo chmod 700 /dev/input # closed to apps, as on a phone
# The kernel tells another path than the one that is given, as with /data/user/0 and /data/data on a phone.
ln -sfn . "$(dirname "$root")/again"; root="$(dirname "$root")/again/root"
ls -lR "$root/sys_prod/etc/bootanimation"; cat "$root/sys_prod/etc/bootanimation/"*.json | head -c 3000; ls -l "$root"; ls -l "$root/system/framework" "$root/vendor/bin" | head -n 60
mkdir -p "$root"/{data,dev,tmp}
try() { printf '\n$ %s\n' "$*"; timeout 20 env -i PATH=/system/bin:/vendor/bin HOME=/data "$harker" "$root" "$@" 2>&1 | grep -v "HiLogBase: Can't connect" | head -30 | cut -c1-300; local s=${PIPESTATUS[0]}; echo "-> $s"; return "$s"; }
grep -rlE '"(CameraDaemon|usb_host|rgm_engine|isulad)"' "$root"/{system,vendor,chip_prod,sys_prod}/etc/init "$root"/vendor/etc/init* 2>/dev/null | sort -u | while read -r f; do echo "== ${f#"$root"}"; grep -A4 -E '"name" *: *"(CameraDaemon|usb_host|rgm_engine|isulad)"' "$f" | cut -c1-200; done
failed=0
try /system/bin/sh sh -c 'echo "HarmonyOS shell, user $(id -u)"; pwd; uname -m; ls / | head -n 30' || failed=1
try /system/bin/sh sh -c 'head -n 5 /system/etc/param/ohos.para; ls -l /system/bin | head -n 5; ps -ef | head -n 3'
for p in toybox param hilog hdc bm aa; do [[ -e "$root/system/bin/$p" ]] && try "/system/bin/$p" "$p" --help; done
# How far init comes. It starts the rest.
printf '\n== init\n'; log="$root/../init.strace"
# What Android refuses an app is refused here too.
gcc -O1 -o "$root/../android" "$(dirname "$0")/android.c" || exit 1
# In a room of its own for processes, so that nothing of it stays behind.
room() { sudo timeout -s KILL "$1" unshare --pid --fork --kill-child=KILL --mount-proc setpriv --reuid "$(id -u)" --regid "$(id -g)" --clear-groups env -i ${FAULT:+FAULT="$FAULT"} ${ROUNDS:+ROUNDS="$ROUNDS"} ${GUIDE_TAP:+GUIDE_TAP="$GUIDE_TAP"} PATH=/usr/bin:/system/bin:/vendor/bin "$root/../android" "${@:2}"; }
cat > "$root/../run.sh" <<'S'
cd "$2"; [[ -z "${3:-}" ]] || { mkfifo "$2/../hands"; "$4" "$2/.." 720 1600 <> "$2/../hands" & sleep 1; "$3" "$2" "$2/../seen" 720 1600 320 > "$2/../screen.log" 2>&1 & sleep 2; }
printf "hilog.buffersize.%s=8388608\n" global app core init > "$2/sys_prod/etc/param/harmou_test.para"
"$1" "$2" /system/bin/init init > /dev/null 2>&1 &
# Where a program faults, for as often as it does.
[[ -z "${FAULT:-}" ]] || (for _ in 1 2; do until p=$(pgrep -f "^harker.*$FAULT" | head -n 1); [[ -n "$p" ]]; do sleep 0.1; done; timeout 200 gdb -q -batch -p "$p" -x "$5" 2>&1 | grep -v '^\[\(New\|Thread\)\|^warning' | tail -n 60; done) > "$2/../fault.log" &
# Its log is read while it runs: it is gone with the last of it.
tapped=
for i in $(seq ${ROUNDS:-32}); do
    sleep 10
    timeout 20 "$1" "$2" /system/bin/hilog hilog -x > "$2/../hilog.new" 2>/dev/null
    [[ $(wc -l < "$2/../hilog.new") -lt 50 ]] || cat "$2/../hilog.new" >> "$2/../hilog.all"
    # As the app does while its screen is seen.
    [[ ! -p "$2/../hands" ]] || timeout 3 bash -c 'echo key 143 > "$1"' _ "$2/../hands"
    # The phone is plugged in meanwhile.
    [[ "$i" != 8 || ! -p "$2/../hands" ]] || timeout 3 bash -c 'echo battery 42 2 > "$1"' _ "$2/../hands"
    [[ "$i" != 14 || ! -p "$2/../hands" ]] || timeout 3 bash -c 'echo key 115 > "$1"' _ "$2/../hands"
    # Opt-in diagnostic: try the visible blue welcome control on the 720x1600 test screen.
    if [[ -n "${GUIDE_TAP:-}" && -z "$tapped" && -p "$2/../hands" && "$i" -ge 10 ]] &&
        grep -q 'WelcomeComp:boot completed!' "$2/../hilog.all"; then
        printf 'Guide touch after %s: ' "$(date -u +%T)"
        ls "$2"/../seen-*.ppm | tail -n 1
        timeout 3 bash -c 'printf "tap 354 1470\n" > "$1"' _ "$2/../hands" && tapped=1
    fi
done
echo "-- where they stand"; for p in /proc/[0-9]*; do readlink $p/cwd; done 2>/dev/null | sed "s#^$2#R#" | sort | uniq -c | sort -rn | head -n 20
echo "-- what runs after 330 seconds"; ps -eo args --no-headers | sed "s#^harker [^ ]* ##" | grep -v '^ps \|^sed \|^sleep \|run.sh\|without_android\|examples/machine' | cut -c1-110 | sort | uniq -c | sort -rn
echo "-- memory"; free -m | head -n 2
awk '!s[$0]++' "$2/../hilog.all" > "$2/../hilog.txt"; wc -l "$2/../hilog.txt"
S
run_guest() {
    room 380 bash "$root/../run.sh" "$harker" "$root" "$display" "$machine" "$(realpath "$(dirname "$0")")/fault.py" || true
}
display=${3:+$(realpath "$3")} machine=${4:+$(realpath "$4")}
# A first start that is cut off while it installs its apps, as on a phone whose app is closed then.
if [[ -n "${CUT_BOOT:-}" ]]; then
    ROUNDS=$CUT_BOOT run_guest > /dev/null; d=$(dirname "$root")
    echo "-- the start that was cut off came to"; grep -aEo 'key: bootevent\.[a-z.]*' "$d/kmsg.log" | tail -n 3
    rm -f "$d"/seen-*.ppm "$d/kmsg.log" "$d/screen.log" "$d"/hilog.{new,all,txt} "$d/hands"
fi
run_guest
if [[ -n "${WARM_BOOT:-}" ]]; then
    guest_dir=$(dirname "$root")
    cold="$guest_dir/cold-boot"
    mkdir -p "$cold"
    for path in "$guest_dir"/seen-*.ppm "$guest_dir"/{kmsg.log,screen.log,hilog.new,hilog.all,hilog.txt,hands}; do
        if [[ -e "$path" ]]; then mv "$path" "$cold/"; fi
    done
    echo "-- first boot account and launcher milestones"
    grep -aEo 'key: bootevent\.(account|launcher)\.ready' "$cold/kmsg.log" | sort -u
    echo "-- restart with the existing guest data"
    run_guest
    for key in bootevent.account.ready bootevent.launcher.ready; do
        if ! grep -aFq "key: $key" "$guest_dir/kmsg.log"; then
            echo "::error::Restart did not reach $key"
            failed=1
        fi
    done
fi
if grep -aq 'powerState=\[BEGIN_SLEEP\]' "$root/../hilog.txt"; then echo "::warning::HarmonyOS' screen went to sleep"; fi
echo "-- battery, volume and language"; grep -aiE 'capacity|batterySoc|uevent|volume|SystemLanguage|SystemLocale' "$root/../hilog.txt" | grep -av HISYSEVENT | cut -c7-230 | awk '{k=$0; gsub(/[0-9]+/,"",k)} !s[k]++' | head -n 60; ls "$root/dev/uevent" | wc -l
# Only whether the guide knows the page by this name.
find "$root" -name '*.hap' -ipath '*startupguide*' 2>/dev/null | head -n 3 | while read -r h; do for k in wlan activation_lock; do echo "guide page $k: $(unzip -p "$h" '*.abc' '*.json' 2>/dev/null | grep -aowF "$k" | wc -l)"; done; done
echo "-- the screen"; head -n 60 "$root/../screen.log" 2>/dev/null | cut -c1-400
short() { sed -E 's/<[0-9]>\[/\n[/g' "$root/../kmsg.log" | grep -av '^$\|Failed to change mode\|INFO\]\[init_service_manager\|Args size is wrong\|ServiceLaunch name' | cut -c1-260; }
echo "-- refused"; sort "$root/../refused.log" 2>/dev/null | head -n 1500 | cut -c1-200 | sed "s/^/REFUSED /"
echo "-- how services ended"; short | grep -a 'Child process' | sed 's/.*Child process //; s/(pid [0-9]*)//' | sort | uniq -c | sort -rn | head -n 70
echo "-- reached"; short | grep -ao 'key: bootevent[a-zA-Z._]*' | awk '!s[$0]++'
echo "-- faults"; cut -c1-900 "$root/../fault.log" 2>/dev/null
echo "-- about the picture"; grep -aE '/(render_service|composer_host|allocator_host|bootanimation|appspawn|com\.ohos\.[a-z]+)[:/]|Harmou:' "$root/../hilog.txt" | grep -av HISYSEVENT | sed -E 's/^[0-9-]+ //' | cut -c1-220 | awk '{k=$0; gsub(/[0-9]+/,"",k)} !s[k]++' | head -n 330
echo "-- drawn last"; sort -u "$root/data/made.txt" 2>/dev/null | head -n 150; sed "s/^/| /" "$root/data/drawn.txt" 2>/dev/null | tail -n 330
echo "-- what is logged most as wrong"; grep -aE ' [EF] [A-Z0-9]+/' "$root/../hilog.txt" | grep -av HISYSEVENT | sed -E 's/^[0-9: .-]+ +[0-9]+ +[0-9]+ //; s/[0-9]{3,}/N/g' | cut -c1-200 | sort | uniq -c | sort -rn | head -n 170
echo "-- where the home screen stood"; f=$(find "$root/data/log" -type f \( -path '*freeze*' -o -path '*faultlog*' \) 2>/dev/null | grep -i "sceneboard\|stack\|appfreeze\|cppcrash\|jscrash" | sort | head -n 4); for x in $f; do echo "## ${x#"$root"}"; head -n 90 "$x" | cut -c1-200; done
echo "-- crashes"; grep -aE ' F [A-Z0-9]+/|Fault|DfxFaultLogger' "$root/../hilog.txt" | cut -c1-230 | head -n 40; ls "$root/data/log/faultlog/temp" "$root/data/log/faultlog/faultlogger" 2>/dev/null | head -n 50
for f in $(ls "$root"/data/log/faultlog/temp/cppcrash* 2>/dev/null | head -n 12); do echo "== $f"; grep -aE -A14 '^(Process name|Reason|Fault thread|LastFatal)' "$f" | cut -c1-190 | head -n 26; done
[[ -n "${TRACE:-}" ]] || exit $failed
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
