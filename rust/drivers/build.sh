#!/usr/bin/env bash
# build.sh OUT: HarmonyOS' side of the screen, as a tree to lay over its "/". Needs rustup's aarch64-unknown-linux-ohos and lld.
# HarmonyOS' libraries are not needed: the linker only has to know their names, so empty ones with these names stand in.
set -euo pipefail
cd "$(dirname "$0")"; out=$(realpath -m "$1"); t=${CARGO_TARGET_DIR:-target}; mkdir -p "$t/names"; t=$(realpath "$t")
empty() { : | ld.lld -m aarch64linux -shared -soname "$1" -o "$t/names/$1" --format=binary /dev/null --format=elf; }
empty libc.so; empty libhilog.so
cat > "$t/names/ld" <<S
#!/bin/sh
# rustc's flags for a C compiler, without those that name what every HarmonyOS program has in its C library.
for a; do shift; case "\$a" in -lc|-lm|-lrt|-lpthread|-lutil|-ldl|-lgcc_s|-lgcc|-lunwind|-nodefaultlibs|-nostartfiles) ;; -Wl,*) set -- "\$@" \$(echo "\${a#-Wl,}" | tr , ' ') ;; *) set -- "\$@" "\$a" ;; esac; done
exec ld.lld -m aarch64linux "\$@" -L "$t/names" --no-as-needed -l:libc.so -l:libhilog.so --unresolved-symbols=ignore-all -z max-page-size=16384 -Bsymbolic
S
chmod +x "$t/names/ld"
CARGO_TARGET_DIR=$t CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$t/names/ld" cargo build --release --target aarch64-unknown-linux-ohos
r="$t/aarch64-unknown-linux-ohos/release"; v="$out/vendor/lib64"; mkdir -p "$v/passthrough/indirect"
cp "$r/libdisplay_buffer_vdi_impl.so" "$v/passthrough/indirect/libdisplay_buffer_vdi_impl.z.so"
[[ ! -e "$r/libdisplay_composer_vdi_impl.so" ]] || cp "$r/libdisplay_composer_vdi_impl.so" "$v/libdisplay_composer_vdi_impl.z.so"
# These end their programs again and again: one wants OpenCL, the other a pointer's path foretold.
mkdir -p "$out/system/lib64/multimodalinput/autorun"; : > "$out/system/lib64/libdisplay_aipq_advanced_scale.so"; : > "$out/system/lib64/multimodalinput/autorun/libpointer_predict_insertion.z.so"
