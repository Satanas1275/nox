#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
NOX_RAM_SHELL=1 ./build.sh sm6225 release
python3 -I - <<'PY'
from pathlib import Path
import gzip

root = Path("build-output")
raw = (root / "nox-boot.img").read_bytes()
size = int.from_bytes(raw[8:12], "little")
assert raw[:8] == b"ANDROID!" and 0 < size <= len(raw)-4096
kernel = gzip.decompress(raw[4096:4096+size])
init = (root / "nox-init.elf").read_bytes()
assert init.startswith(b"\x7fELF") and init in kernel
for marker in (b"RAM shell V1", b"Probing FocalTech", b"Preparing guarded double-buffered DMA0"):
    assert marker in kernel, marker
for marker in (b"Probing microSD host", b"Mounting ext4 root", b"Publish ME INIT", b"Starting embedded graphical init"):
    assert marker not in kernel, marker
PY
cp build-output/nox-boot{,-ram-shell-v1}.img
cp build-output/nox-kernel-{sm6225,ram-shell-v1}.elf
sha256sum build-output/nox-boot-ram-shell-v1.img
