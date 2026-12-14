#!/bin/bash
# Keep the already tested preflight images separate from the first live CP test.
set -euo pipefail
cd "$(dirname "$0")/.."
NOX_GPU_PATH=submit ./build.sh sm6225 release
python3 -I - <<'PY'
from pathlib import Path
import gzip

raw = Path("build-output/nox-boot.img").read_bytes()
size = int.from_bytes(raw[8:12], "little")
assert raw[:8] == b"ANDROID!" and size <= len(raw)-4096
kernel = gzip.decompress(raw[4096:4096+size])
fw = Path("../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom")
assert (fw / "a630_sqe.fw").read_bytes()[4:] in kernel
assert b"Publish ME INIT" in kernel and b"CP shadow confirmed" in kernel
assert b"CP cold register test" not in kernel
PY
cp build-output/nox-boot.img build-output/nox-boot-rpm-adreno-submit-v1.img
cp build-output/nox-kernel-sm6225.elf build-output/nox-kernel-rpm-adreno-submit-v1.elf
sha256sum build-output/nox-boot-rpm-adreno-submit-v1.img
