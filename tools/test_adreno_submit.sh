#!/bin/bash
# Host tests use rustc directly, so expand the zap -> resolve feature here.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build-output
rustc --edition=2024 --test tools/qmi_decode.rs -o build-output/client-tests
build-output/client-tests --quiet
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/topaz_camera.rs -o build-output/camera-tests
build-output/camera-tests --quiet
rustc --edition=2024 --test tools/adreno_preflight_tests.rs -o build-output/preflight-tests
build-output/preflight-tests --quiet
python3 tools/desktop_font.py
python3 tools/desktop_music.py
export NOX_DESKTOP_PCM="$PWD/build-output/desktop.pcm"
export NOX_DESKTOP_FONT="$PWD/build-output/desktop.font"
for profile in desktop system mixer pad motion present zap resolve submit write; do
    args=()
    if [[ $profile != submit ]]; then
        args=(--cfg "feature=\"rpm_gpu_${profile}_probe\"")
    fi
    # rustc does not resolve the Cargo feature chain.
    case "$profile" in
        desktop) args+=(--cfg 'feature="rpm_gpu_system_probe"') ;&
        system) args+=(--cfg 'feature="rpm_gpu_mixer_probe"') ;&
        mixer) args+=(--cfg 'feature="rpm_gpu_pad_probe"') ;&
        pad) args+=(--cfg 'feature="rpm_gpu_motion_probe"') ;&
        motion) args+=(--cfg 'feature="rpm_gpu_present_probe"') ;&
        present) args+=(--cfg 'feature="rpm_gpu_zap_probe"') ;&
        zap) args+=(--cfg 'feature="rpm_gpu_resolve_probe"') ;;
    esac
    echo "Testing $profile"
    rustc --edition=2024 "${args[@]}" --test tools/adreno_submit_tests.rs -o "build-output/$profile-tests"
    "build-output/$profile-tests" --quiet
done
