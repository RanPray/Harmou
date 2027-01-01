#!/usr/bin/env bash
# What a question about HarmonyOS' own files needs, without a start: look.sh ROOT. Changes with the question.
cd "$1" || exit 1
find . -iname '*code_crypto*' -o -iname '*code_decrypt*' -o -iname '*bootvideo*' -o -iname '*bootpic*' | head -n 20
lib=$(find . -name 'libinstalls.z.so' | head -n 1); ls -l "$lib"
strings -n 5 "$lib" | grep -iE 'crypt|dlsym|metadata' | head -n 120
nm -DC --undefined-only "$lib" | grep -iE 'crypt|dlsym|verif' | head -n 40
grep -rl 'code_crypto_metadata' system vendor chip_prod sys_prod 2>/dev/null | head -n 20
