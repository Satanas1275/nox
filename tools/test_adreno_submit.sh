#!/bin/bash
# Host tests use rustc directly, so expand the zap -> resolve feature here.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build-output
rustc --edition=2024 --test tools/adreno_preflight_tests.rs -o build-output/preflight-tests
build-output/preflight-tests --quiet
for profile in pad motion present zap resolve submit write; do
    args=()
    if [[ $profile != submit ]]; then
        args=(--cfg "feature=\"rpm_gpu_${profile}_probe\"")
    fi
    if [[ $profile == pad ]]; then
        args+=(--cfg 'feature="rpm_gpu_motion_probe"')
    fi
    if [[ $profile == motion || $profile == pad ]]; then
        args+=(--cfg 'feature="rpm_gpu_present_probe"')
    fi
    if [[ $profile == present || $profile == motion || $profile == pad ]]; then
        args+=(--cfg 'feature="rpm_gpu_zap_probe"')
    fi
    if [[ $profile == zap || $profile == present || $profile == motion || $profile == pad ]]; then
        args+=(--cfg 'feature="rpm_gpu_resolve_probe"')
    fi
    echo "Testing $profile"
    rustc --edition=2024 "${args[@]}" --test tools/adreno_submit_tests.rs -o "build-output/$profile-tests"
    "build-output/$profile-tests" --quiet
done
