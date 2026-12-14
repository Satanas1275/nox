#!/bin/bash
# Build the two temporary boot images. No fastboot, device or flash access.
set -euo pipefail
cd "$(dirname "$0")/.."
for path in sqe preflight; do
    NOX_GPU_PATH="$path" ./build.sh sm6225 release
    python3 -I - "$path" <<'PY'
import gzip
from pathlib import Path
import sys

image = Path("build-output/nox-boot.img").read_bytes()
size = int.from_bytes(image[8:12], "little")
assert image[:8] == b"ANDROID!" and size <= len(image) - 4096
kernel = gzip.decompress(image[4096:4096+size])
tree = Path("../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom")
assert (tree / "a630_sqe.fw").read_bytes()[4:] in kernel
assert b"SID pair verified" in kernel
preflight = sys.argv[1] == "preflight"
assert (b"CP cold register test" in kernel) == preflight
for suffix in ("mdt","b02"):
    file = tree / "sm6225/XIAOMI/TAPAS" / ("a610_zap." + suffix)
    assert (file.read_bytes() in kernel) == preflight
PY
    tag="$path-v1"
    if [[ "$path" == sqe ]]; then tag=sqe-v2; fi
    cp build-output/nox-boot.img "build-output/nox-boot-rpm-adreno-$tag.img"
    cp build-output/nox-kernel-sm6225.elf "build-output/nox-kernel-rpm-adreno-$tag.elf"
done
sha256sum build-output/nox-boot-rpm-adreno-{sqe-v2,preflight-v1}.img
