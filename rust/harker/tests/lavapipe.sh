#!/usr/bin/env bash
# lavapipe.sh ROOT: a GPU in software for tests on a computer. Mesa's lavapipe as Alpine Linux builds it, whose C library is the one
# HarmonyOS' descends from, takes the place of the driver for Mali. Needs docker and patchelf, on ARM64.
set -euo pipefail
to="$1/vendor/lib64/passthrough"; mkdir -p "$to"; t=$(mktemp -d)
docker run --rm -v "$t:/out" alpine:3.22 sh -ec '
  apk add --no-cache mesa-vulkan-swrast >/dev/null
  cp /usr/lib/libvulkan_lvp.so /out/
  ldd /usr/lib/libvulkan_lvp.so | sed -n "s/.* => \(.*\) (.*/\1/p" | grep -v ld-musl | while read -r l; do cp -L "$l" /out/; done; chmod -R a+rwX /out'
for l in "$t"/*; do
    patchelf --set-rpath /vendor/lib64/passthrough "$l"
    patchelf --replace-needed libc.musl-aarch64.so.1 libc.so "$l"
done
cp "$t"/* "$to/"; mv "$to/libvulkan_lvp.so" "$to/vulkan.mali.so"; ls -l "$to"
