#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build-output
rustc --edition=2024 tools/audio_trace.rs -o build-output/audio-trace
rustc --edition=2024 --test tools/audio_trace.rs -o build-output/audio-trace-tests
build-output/audio-trace-tests --quiet
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/topaz_apm.rs -o build-output/apm-tests
build-output/apm-tests --quiet
rustc --edition=2024 --test tools/rpm_glink_session_plan_tests.rs -o build-output/audio-power-tests
build-output/audio-power-tests --quiet
rustc --edition=2024 --test tools/adsp_tests.rs -o build-output/adsp-tests
build-output/adsp-tests --quiet
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/topaz.rs -o build-output/topaz-tests
build-output/topaz-tests --quiet
python3 tools/desktop_music.py
export NOX_DESKTOP_PCM="$PWD/build-output/desktop.pcm"
if [[ ! -s "$NOX_DESKTOP_PCM" ]]; then exit 0; fi
rustc --edition=2024 -O tools/music_preview.rs -o build-output/music-preview
rustc --edition=2024 --target aarch64-unknown-none-softfloat -C opt-level=3 -C panic=abort -C relocation-model=static -C link-arg=-z -C link-arg=max-page-size=65536 tools/music_linux.rs -o build-output/nox-music-linux-arm64
cp tools/speaker_linux.py build-output/
if command -v qemu-aarch64 >/dev/null; then
    reference=$(build-output/music-preview | sha256sum)
    arm=$(qemu-aarch64 build-output/nox-music-linux-arm64 | sha256sum)
    [[ "$reference" == "$arm" ]]
    echo "ARM64 Linux PCM matches the host renderer"
fi
