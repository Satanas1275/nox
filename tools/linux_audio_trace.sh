#!/bin/bash
# Compile a diagnostic object only. No installation or writes to Linux sources.
set -euo pipefail
cd "$(dirname "$0")/.."
linux="$(realpath ../linux)"
out="$PWD/build-output/linux-trace"
mod="$PWD/build-output/linux-audio"
mkdir -p "$out" "$mod"
cp ../tapas-mainline-project/staging/kernel/sm6225_defconfig "$out/.config"
cp "$linux/drivers/soc/qcom/smd-rpm.c" "$mod/"
patch --batch "$mod/smd-rpm.c" < tools/topaz-audio-rpm.patch
printf 'obj-m := smd-rpm.o\n' > "$mod/Kbuild"
args=(-C "$linux" ARCH=arm64 CC=clang CROSS_COMPILE=aarch64-linux-gnu- O="$out" LOCALVERSION= -j4)
make "${args[@]}" olddefconfig prepare
make "${args[@]}" M="$mod" smd-rpm.o
grep -aq NOX_RPM "$mod/smd-rpm.o"
