#!/usr/bin/env bash
# Opens the app in a running emulator, goes through its pages, imports and prepares a made-up package, and keeps pictures:
#   test-emulator.sh APK PACKAGE.zip FOLDER
set -euo pipefail
apk=$1 package=$2 out=$3
app=app.harmou.android
mkdir -p "$out"
density=$(adb shell wm density | grep -o '[0-9]*$' | tail -1)
size=$(adb shell wm size | grep -o '[0-9]*x[0-9]*' | tail -1)
# Places are in the app's own measure.
width=$((${size%x*} * 160 / density)) height=$((${size#*x} * 160 / density))
end() { adb logcat -d > "$out/logcat.txt"; adb exec-out screencap -p > "$out/end.png"; printf '%s\n' "$1" >&2; exit 1; }
shot() { sleep "${2:-2}"; adb exec-out screencap -p > "$out/$1.png"; adb shell pidof "$app" > /dev/null || end "the app has ended before $1"; }
tap() { adb shell input tap $(($1 * density / 160)) $(($2 * density / 160)); }
wait_for() { for _ in $(seq 60); do if adb logcat -d -s Harmou | grep -q "$1"; then return; fi; sleep 1; done; end "never said: $1"; }
# Presses what another app shows under a text.
press() {
    local try at a b c d
    for try in $(seq 25); do
        adb shell uiautomator dump /sdcard/ui.xml > /dev/null 2>&1 || true
        at=$(adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep -m1 "text=\"$1\"" | sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p') || true
        # Its list of recent files does not grow by itself; pulled down it looks again.
        if [[ -z "$at" ]] && (( try % 5 == 0 )); then adb shell input swipe 500 700 500 1500; fi
        if [[ -n "$at" ]]; then read -r a b c d <<< "$at"; adb shell input tap $(((a + c) / 2)) $(((b + d) / 2)); return; fi
        sleep 1
    done
    end "not on the screen: $1"
}
adb install -r "$apk"
# Just after the start the storage may not be there yet.
for i in $(seq 60); do adb push "$package" "/sdcard/Download/my file (1).bin" && break; (( i < 60 )); sleep 3; done
adb logcat -c
adb shell am start -W -n "$app/.HarmouActivity"
shot 1-welcome 8
bottom=$((height - 24 - 16 - 27))
tap $((width / 2)) $bottom; shot 2-check
tap $((width * 3 / 4)) $bottom; shot 3-firmware
tap $((width / 2)) $bottom; shot 4-home
bar=$((height - 24 - 10 - 32))
tap $((width / 2)) $bar; shot 5-device
tap $((width * 5 / 6)) $bar; shot 6-settings
tap $((width / 6)) $bar; sleep 1
# The buttons of the firmware card on the home page, under the status bar.
top=$(($(adb shell dumpsys window | grep -m1 -oE 'type=statusBars frame=\[0,0\]\[[0-9]+,[0-9]+' | grep -o '[0-9]*$' || echo $((24 * density / 160))) * 160 / density))
tap $((width * 3 / 4)) $((top + 566)); shot 7-picker 4
# Only what is inside counts, not the name.
press "my file (1).bin"
wait_for Import; shot 8-ready 4
tap $((width / 2)) $((top + 590)); shot 9-preparing 1
wait_for "prepared in"; shot 10-prepared 3
adb shell input keyevent KEYCODE_HOME; sleep 2
adb shell am start -W -n "$app/.HarmouActivity"; shot 11-again 3
adb shell cmd locale set-app-locales "$app" --locales ar || true
shot 12-arabic 3
adb logcat -d > "$out/logcat.txt"
if grep -A3 -E "FATAL EXCEPTION|Fatal signal" "$out/logcat.txt" | grep -q "$app"; then exit 1; fi
# Test the real Android compositor, including replacing the previous hardware buffer.
# Prevent Android's one-time fullscreen tutorial from covering screenshot sample points.
adb shell settings put secure immersive_mode_confirmations confirmed
adb shell am force-stop "$app"
adb shell am start -W -n "$app/.HarmouActivity" --ez harmou_compositor_test true
wait_for "Android GPU driver selection: bundled, imported, bundled"
wait_for "HarmonyOS frame available to open"
shot 13-before-enter 4
foreground=$(adb logcat -d -s Harmou)
if grep -q "compositor test submitted" <<< "$foreground"; then end "guest opened before tapping Enter"; fi
# The preceding Arabic language test leaves the app in RTL, where Open is on the right.
tap $((width * 3 / 4)) $((height - 24 - 74 - 66 + 27))
wait_for "compositor test submitted"
shot 14-compositor 2
# Back is HarmonyOS' there; its window is a card of its own, beside Harmou's.
adb shell input keyevent KEYCODE_BACK; sleep 1
adb shell dumpsys activity activities | grep -q "topResumedActivity.*android.app.NativeActivity" || end "Back has left HarmonyOS"
[[ $(adb shell dumpsys activity recents | grep -cE "^ *\* Recent #.*app\.harmou") == 2 ]] || { adb shell dumpsys activity recents | grep "Recent #" >&2; end "not two cards in Recents"; }
adb shell am start -W -n "$app/.HarmouActivity"
wait_for "Guest display attached: false"
shot 15-back-to-harmou
tap $((width * 3 / 4)) $((height - 24 - 74 - 66 + 27))
shot 16-compositor-reentered 3
adb shell input keyevent KEYCODE_HOME
sleep 2
adb shell am start -W -n "$app/.HarmouActivity"
shot 17-resumed-controls 4
tap $((width * 3 / 4)) $((height - 24 - 74 - 66 + 27))
shot 18-compositor-after-resume 3
foreground=$(adb logcat -d -s Harmou)
if [[ $(grep -c "compositor test submitted" <<< "$foreground") != 1 ]]; then end "guest frame was regenerated on reentry"; fi
for image in "$out/14-compositor.png" "$out/16-compositor-reentered.png" "$out/18-compositor-after-resume.png"; do
    read -r pixels_w pixels_h < <(identify -format '%w %h\n' "$image")
    for corner in 0 1 2 3; do
        x=$((pixels_w * (1 + 2 * (corner % 2)) / 4))
        y=$((pixels_h * (1 + 2 * (corner / 2)) / 4))
        # Read a 1 px RGB sample from each quadrant; allow compositor color conversion.
        channels=$(convert "$image" -crop "1x1+$x+$y" +repage -alpha off -depth 8 rgb:- | od -An -tu1)
        read -r r g b <<< "$channels"
        case "$corner" in
            0) (( r > 170 && g < 110 && b < 110 )) || end "red quadrant missing: $channels" ;;
            1) (( r < 110 && g > 150 && b < 110 )) || end "green quadrant missing: $channels" ;;
            2) (( r < 110 && g < 110 && b > 170 )) || end "blue quadrant missing: $channels" ;;
            3) (( r > 170 && g > 150 && b < 110 )) || end "yellow quadrant missing: $channels" ;;
        esac
    done
done
echo "Android compositor: all four quadrants visible before and after reentry"
