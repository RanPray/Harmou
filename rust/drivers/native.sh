#!/usr/bin/env bash
# native.sh OUT: what .github/actions/parts and drivers/mali have built in build/, as a tree to lay over HarmonyOS' "/".
set -euo pipefail
cd "$(dirname "$0")/../.."; v="$1/vendor"; p="$v/lib64/passthrough"; c="$v/lib64/chipsetsdk"
mkdir -p "$p/indirect" "$c" "$v/etc/vulkan/icd.d" "$1/system/lib64/ndk"
cp build/vulkan.tu.so build/vulkan.mali.so build/vendor/lib64/passthrough/vulkan.msh.so "$p/"
[[ ! -e build/vulkan.mali.jm.so ]] || cp build/vulkan.mali.jm.so "$p/"
printf '{"file_format_version":"1.0","ICD":{"library_path":"/vendor/lib64/passthrough/vulkan.msh.so","api_version":"1.3.231"}}\n' > "$v/etc/vulkan/icd.d/vulkan_driver_v200.json"
# OpenGL ES on top of Vulkan, by the names that HarmonyOS loads; it ends a program that finds no OpenCL, so that is there in name.
for f in build/gles/*_impl.so build/gles/libgallium*.so; do cp "$f" "$p/"; ln -sf "../passthrough/${f##*/}" "$c/"; done
ln -sf libEGL_impl.so "$p/libOpenCL_impl.so"; ln -sf ../passthrough/libOpenCL_impl.so "$c/"
# Keys and passwords: what HUAWEI's security chip does, in software.
cp build/chip/libpin_auth_interface_service_3.0.z.so build/chip/libuser_auth_interface_service_4.1.z.so "$v/lib64/"
cp build/chip/libhuks_ca_hdi.z.so "$p/indirect/"
cp build/libteec.so build/chip/libuser_auth_tee.z.so "$1/system/lib64/ndk/"
