#!/bin/bash
# Reproducible host/QEMU regression checks; does not access a physical phone.
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"
mkdir -p build-output

printf '\n== ELF64 parser tests ==\n'
rustc --edition=2024 --test kernel/src/elf.rs \
  -o build-output/nox-elf-tests
build-output/nox-elf-tests

printf '\n== ext4 extent decoder tests ==\n'
rustc --edition=2024 --test kernel/src/fs/extent.rs \
  -o build-output/nox-extent-tests
build-output/nox-extent-tests

printf '\n== ext4 superblock geometry tests ==\n'
rustc --edition=2024 --test kernel/src/fs/superblock.rs \
  -o build-output/nox-superblock-tests
build-output/nox-superblock-tests

printf '\n== FocalTech protocol tests ==\n'
rustc --edition=2024 --test kernel/src/input/focaltech.rs \
  -o build-output/nox-focaltech-tests
build-output/nox-focaltech-tests

printf '\n== Shell navigation and gesture tests ==\n'
rustc --edition=2024 --test userspace/init/src/shell.rs \
  -o build-output/nox-shell-tests
build-output/nox-shell-tests

printf '\n== QEMU kernel and EL0 ==\n'
./build.sh qemu_virt debug
python3 -I tools/check_init_layout.py build-output/nox-init.elf
python3 -I tools/smoke_qemu.py

printf '\n== Topaz production image ==\n'
./build.sh sm6225 debug

printf '\n== SM6225 graphics and synthetic input ==\n'
./build.sh sm6225_gfxtest debug
python3 -I tools/capture_gfxtest.py

git diff --check
printf '\nAll host and QEMU checks passed.\n'
