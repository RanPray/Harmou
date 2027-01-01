#!/usr/bin/env bash
# What a question about HarmonyOS' own files needs, without a start: look.sh ROOT. Changes with the question.
cd "$1" || exit 1
lib=$(find . -name 'libhicollie.z.so' | head -n 1); ls -l "$lib"
strings -t x -n 4 "$lib" | grep -iE 'proc|spawn|ipc|proxy|foundation|beta|param|const\.' | head -n 90
objdump -dC --no-show-raw-insn "$lib" > "$1/../dis"; grep -n 'SetIPCProxyLimit' "$1/../dis" | head
n=$(grep -n 'bl.*SetIPCProxyLimit' "$1/../dis" | head -n 1 | cut -d: -f1); sed -n "$((n - 110)),$((n + 6))p" "$1/../dis"
