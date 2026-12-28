#!/bin/bash
# Keep the already tested preflight images separate from the first live CP test.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-submit}" in
    desktop) tag=desktop-v55 ;;
    system) tag=system-v36 ;;
    mixer) tag=mixer-v34 ;;
    pad) tag=pad-v33 ;;
    motion) tag=motion-v32 ;;
    present) tag=present-v31 ;;
    zap) tag=zap-v30 ;;
    resolve) tag=resolve-v27 ;;
    submit) tag=submit-v24 ;;
    write) tag=write-v20 ;;
    roq) tag=roq-v23 ;;
    *) echo "Usage: $0 [submit|resolve|desktop|system|mixer|pad|motion|present|zap|write|roq]" >&2; exit 2 ;;
esac
NOX_GPU_PATH="${1:-submit}" ./build.sh sm6225 release
python3 -I - "$tag" <<'PY'
from pathlib import Path
import gzip
import sys

raw = Path("build-output/nox-boot.img").read_bytes()
size = int.from_bytes(raw[8:12], "little")
assert raw[:8] == b"ANDROID!" and size <= len(raw)-4096
kernel = gzip.decompress(raw[4096:4096+size])
fw = Path("../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom")
assert (fw / "a630_sqe.fw").read_bytes()[4:] in kernel
assert b"Publish ME INIT" in kernel and b"CP shadow confirmed" in kernel
assert b"CP cold register test" not in kernel
assert b"ROQ pair write" in kernel
assert b"SQE RX L1=" in kernel and b"CPU L3 slot=" in kernel
assert b"CP tile 256 pixels verified" in kernel
mixer = sys.argv[1] == "mixer-v34"
assert (b"V34 mixer" in kernel) == mixer
pad = sys.argv[1] == "pad-v33"
assert (b"V33 touch" in kernel) == pad
system = sys.argv[1] == "system-v36"
assert (b"V36 system" in kernel) == system
assert kernel == Path("build-output/kernel-with-header.bin").read_bytes()
assert raw[12:16] == bytes(4) and not any(raw[4096+size:])
desktop = sys.argv[1] == "desktop-v55"
assert (b"V55 desktop" in kernel) == desktop
if desktop:
    assert b"Tester alim. DSP" not in kernel and b"Verifier RPM sans envoi" in kernel
    assert b"Activer XO seul" in kernel and b"XO ACK 2/2" in kernel
    assert b"Charger DSP" in kernel and b"Demarrer DSP" in kernel
    assert Path("build-output/topaz-adsp.bin").read_bytes() in kernel
    assert Path("build-output/desktop.font").read_bytes() in kernel
    track=Path("build-output/desktop.pcm").read_bytes()
    assert not track or track in kernel
motion = system or mixer or pad or sys.argv[1] == "motion-v32"
assert (b"V32 motion" in kernel) == motion
present = desktop or motion or sys.argv[1] == "present-v31"
assert (b"V31 GPU scanout" in kernel) == present
zap = present or sys.argv[1] == "zap-v30"
resolve = zap or sys.argv[1] == "resolve-v27"
assert (b"V30 ZAP" in kernel) == zap
for ext in ("mdt", "b02"):
    blob = (fw / f"sm6225/XIAOMI/TAPAS/a610_zap.{ext}").read_bytes()
    assert (blob in kernel) == zap
assert (b"V27 GMEM RESOLVE" in kernel) == (resolve and not zap)
assert (b"GMEM O X verified" in kernel) == (resolve and not zap)
assert (b"GMEM and A2D verified" in kernel) == zap
assert (b"A2D texture N" in kernel) == zap
assert b"UCHE CLIENT PF read 1 (Topaz)" in kernel and b"TSENS " in kernel
if resolve:
    assert b"A2D O and X verified" not in kernel
    assert b"GBIF minus ref" in kernel
    assert b"GBIF reference without pixels" in kernel and b"GBIF AXI counters" in kernel
    assert b"GMEM load and store" in kernel and b"Seed and source sample verified" in kernel
else:
    assert b"A2D O and X verified" in kernel
    assert b"Destination seed verified" in kernel and b"RB cycles=" in kernel
    assert b"CCU 2D reads=" in kernel and b"Fences color=" in kernel
    assert b"A2D info=" in kernel and b"A610 UCHE ranges" in kernel
    assert b"Solid first=" in kernel and b"Clear RGBA=" in kernel
    assert b"CP controls=" in kernel
    assert b"CCU ctrl=" in kernel and b"SP output=" in kernel
    assert b"UCHE TP req=" in kernel and b"TSENS " in kernel
    assert b"Render before CP samples" in kernel and b"CP readback only" in kernel
assert (b"V20 RO write probe" in kernel) == (sys.argv[1] == "write-v20")
assert (b"V24 SM6225 memory modes" in kernel) == (not resolve and sys.argv[1] != "write-v20")
assert (b"V27 SM6225 memory modes" in kernel) == resolve
assert (b"WARN ROQ2 zero" in kernel) == (sys.argv[1] == "roq-v23")
PY
cp build-output/nox-boot.img build-output/nox-boot-rpm-adreno-$tag.img
cp build-output/nox-kernel-sm6225.elf build-output/nox-kernel-rpm-adreno-$tag.elf
sha256sum build-output/nox-boot-rpm-adreno-$tag.img
