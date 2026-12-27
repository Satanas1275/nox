#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
NOX_TOPAZ_INVENTORY=1 ./build.sh sm6225 release
python3 -I - <<'PY'
from pathlib import Path
import gzip

raw = Path("build-output/nox-boot.img").read_bytes()
size = int.from_bytes(raw[8:12], "little")
assert raw[:8] == b"ANDROID!" and 0 < size <= len(raw)-4096
kernel = gzip.decompress(raw[4096:4096+size])
assert b"Topaz inventory V1" in kernel and b"TSENS SROT" in kernel
assert b"Publish ME INIT" not in kernel
PY
cp build-output/nox-boot{,-topaz-inventory-v1}.img
cp build-output/nox-kernel-{sm6225,topaz-inventory-v1}.elf
sha256sum build-output/nox-boot-topaz-inventory-v1.img
