#!/usr/bin/env bash
# lavapipe.sh ROOT: a GPU in software for tests on a computer. Mesa's lavapipe as Alpine Linux builds it, whose C library is the one
# HarmonyOS' descends from, takes the place of the driver for Mali. Needs docker, patchelf and libvulkan-dev, on ARM64.
set -euo pipefail
to="$1/vendor/lib64/passthrough"; mkdir -p "$to"; t=$(mktemp -d)
docker run --rm -v "$t:/out" alpine:3.22 sh -ec '
  apk add --no-cache mesa-vulkan-swrast >/dev/null
  cp /usr/lib/libvulkan_lvp.so /out/
  ldd /usr/lib/libvulkan_lvp.so | sed -n "s/.* => \(.*\) (.*/\1/p" | grep -v ld-musl | while read -r l; do cp -L "$l" /out/; done; chmod -R a+rwX /out'
# What HarmonyOS' C library leaves out, like pthread_cancel, does nothing here.
libc=$(find "$1/system/lib64" "$1/system/lib" -name 'ld-musl-aarch64.so.1' -type f | head -n 1); [[ -n "$libc" ]]
names() { nm -D --without-symbol-versions "$@" 2>/dev/null; }
comm -23 <(names --undefined-only "$t"/* | awk '$1 == "U" {print $2}' | sort -u) <(names --defined-only "$t"/* "$libc" | awk 'NF == 3 {print $3}' | sort -u) > "$t.left"
echo "left out: $(tr '\n' ' ' < "$t.left")"
sed 's/.*/long &(void) { return 0; }/' "$t.left" | gcc -shared -fPIC -nostdlib -fno-builtin -w -Wl,-soname,libleft.so -x c - -o "$t/libleft.so"
for l in "$t"/*; do
    [[ "$l" == */libleft.so ]] || patchelf --add-needed libleft.so "$l"
    patchelf --set-rpath /vendor/lib64/passthrough "$l"
    patchelf --replace-needed libc.musl-aarch64.so.1 libc.so "$l"
done
cp "$t"/* "$to/"; mv "$to/libvulkan_lvp.so" "$to/vulkan.lvp.so"
gcc -shared -fPIC -O1 -mno-outline-atomics -nostdlib -fvisibility=hidden -fno-stack-protector -w "$(dirname "$0")/lavapipe.c" -o "$to/vulkan.mali.so"
patchelf --add-needed libc.so --add-needed libhilog.so "$to/vulkan.mali.so"; ls -l "$to"
# Lavapipe takes files as memory only where it can open this; it then just maps them.
mkdir -p "$1/dev"; : > "$1/dev/udmabuf"
