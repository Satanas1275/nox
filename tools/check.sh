#!/bin/bash
# Reproducible host/QEMU regression checks; does not access a physical phone.
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"
mkdir -p build-output

rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/topaz.rs -o build-output/topaz-tests
build-output/topaz-tests
for driver in qrtr qmi; do
    rustc --edition=2024 --test "kernel/src/arch/aarch64/drivers/$driver.rs" -o "build-output/$driver-tests"
    "build-output/$driver-tests"
done
rustc --edition=2024 tools/qmi_decode.rs -o build-output/qmi-decode
printf "1A:06:08:00:10:0F:18:03\n" | build-output/qmi-decode proximity | grep -Fx "near=false distance=15 accuracy=3"

printf '\n== ELF64 parser tests ==\n'
rustc --edition=2024 --test kernel/src/elf.rs \
  -o build-output/nox-elf-tests
build-output/nox-elf-tests

printf '\n== ext4 parser and in-memory driver tests ==\n'
rustc --edition=2024 --test kernel/src/fs/host_tests.rs \
  -o build-output/nox-ext4-tests
build-output/nox-ext4-tests

printf '\n== DPU selection and flush-planning tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/dpu_plan.rs \
  -o build-output/nox-dpu-plan-tests
build-output/nox-dpu-plan-tests

printf '\n== SMMU stream and context-layout tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/smmu_plan.rs \
  -o build-output/nox-smmu-plan-tests
build-output/nox-smmu-plan-tests

printf '\n== Reversible heap-framebuffer guard tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/heap_fb_plan.rs \
  -o build-output/nox-heap-fb-plan-tests
build-output/nox-heap-fb-plan-tests

printf '\n== DPU flip alias tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/flip_plan.rs \
  -o build-output/nox-flip-plan-tests
build-output/nox-flip-plan-tests

printf '\n== Reversible DMA0 overlay planning tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/overlay_plan.rs \
  -o build-output/nox-overlay-plan-tests
build-output/nox-overlay-plan-tests

printf '\n== Read-only SM6225 GPUCC decoding tests ==\n'
rustc --edition=2024 --test tools/gpu_gmu_tests.rs \
  -o build-output/nox-gpucc-plan-tests
build-output/nox-gpucc-plan-tests

printf '\n== Pure SM6225 GPU power-planning tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/gpucc_power_plan.rs \
  -o build-output/nox-gpucc-power-plan-tests
build-output/nox-gpucc-power-plan-tests

printf '\n== Read-only SM6225 GCC GPU-clock tests ==\n'
rustc --edition=2024 --test tools/gpu_gcc_bus_tests.rs \
  -o build-output/nox-gpu-gcc-plan-tests
build-output/nox-gpu-gcc-plan-tests

printf '\n== Read-only SM6225 RPM message-RAM tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/rpm_msg_ram_plan.rs \
  -o build-output/nox-rpm-msg-ram-plan-tests
build-output/nox-rpm-msg-ram-plan-tests

printf '\n== Pure SM6225 GPU RPM resource/packet-plan tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/rpm_gpu_path_plan.rs \
  -o build-output/nox-rpm-gpu-path-plan-tests
build-output/nox-rpm-gpu-path-plan-tests

printf '\n== Pure SM6225 RPM GLINK handshake-plan tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/rpm_glink_handshake_plan.rs \
  -o build-output/nox-rpm-glink-handshake-plan-tests
build-output/nox-rpm-glink-handshake-plan-tests

printf '\n== Pure SM6225 RPM GLINK transport-plan tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/rpm_glink_transport_plan.rs \
  -o build-output/nox-rpm-glink-transport-plan-tests
build-output/nox-rpm-glink-transport-plan-tests

printf '\n== Pure SM6225 RPM pipeline integration tests ==\n'
rustc --edition=2024 --test tools/rpm_pipeline_plan_tests.rs \
  -o build-output/nox-rpm-pipeline-plan-tests
build-output/nox-rpm-pipeline-plan-tests

printf '\n== Bounded resource-free RPM GLINK session tests ==\n'
rustc --edition=2024 --test tools/rpm_glink_session_plan_tests.rs \
  -o build-output/nox-rpm-glink-session-plan-tests
build-output/nox-rpm-glink-session-plan-tests

printf '\n== Qualcomm SCM query-only descriptor tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/qcom_scm_plan.rs \
  -o build-output/nox-qcom-scm-plan-tests
build-output/nox-qcom-scm-plan-tests

printf '\n== Adreno firmware metadata tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_firmware.rs \
  -o build-output/nox-adreno-firmware-tests
build-output/nox-adreno-firmware-tests

printf '\n== Adreno A6xx ring-register planning tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_hw_plan.rs \
  -o build-output/nox-adreno-hw-plan-tests
build-output/nox-adreno-hw-plan-tests

printf '\n== Qualcomm MDT firmware-layout tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_mdt.rs \
  -o build-output/nox-adreno-mdt-tests
build-output/nox-adreno-mdt-tests

printf '\n== Pure Adreno zap PAS planning tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_zap_plan.rs \
  -o build-output/nox-adreno-zap-plan-tests
build-output/nox-adreno-zap-plan-tests

printf '\n== Adreno SMMU stream and register-window tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_smmu_plan.rs \
  -o build-output/nox-adreno-smmu-plan-tests
build-output/nox-adreno-smmu-plan-tests
rustc --edition=2024 --test tools/adreno_vm_tests.rs -o build-output/nox-adreno-vm-tests
build-output/nox-adreno-vm-tests
rustc --edition=2024 --test tools/adreno_preflight_tests.rs -o build-output/nox-preflight-tests
build-output/nox-preflight-tests --skip real_topaz_firmware_and_pm4_walk --skip adreno_
rustc --edition=2024 --test tools/adreno_submit_tests.rs -o build-output/nox-submit-tests
build-output/nox-submit-tests submit_
rustc --edition=2024 --cfg 'feature="rpm_gpu_write_probe"' --test tools/adreno_submit_tests.rs -o build-output/nox-write-tests
build-output/nox-write-tests write_probe submit_only_sqe_executable
if [[ -f ../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom/a630_sqe.fw ]]; then
    build-output/nox-preflight-tests --exact real_topaz_firmware_and_pm4_walk
fi


printf '\n== Adreno PM4 command-stream encoding tests ==\n'
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/adreno_pm4.rs \
  -o build-output/nox-adreno-pm4-tests
build-output/nox-adreno-pm4-tests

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

printf '\n== Topaz read-only RPM message-RAM diagnostic build ==\n'
NOX_RPM_PROBE=1 ./build.sh sm6225 release

printf '\n== Topaz bounded RPM GLINK handshake-only diagnostic build ==\n'
NOX_RPM_HANDSHAKE_PROBE=1 ./build.sh sm6225 release

printf '\n== Topaz single VDDCX enable diagnostic build ==\n'
NOX_RPM_VDDCX_ENABLE_PROBE=1 ./build.sh sm6225 release

printf '\n== Topaz VDDCX LOW_SVS active/sleep diagnostic build ==\n'
NOX_RPM_VDDCX_LOW_SVS_PROBE=1 ./build.sh sm6225 release

printf '\n== Topaz VDDCX plus EBI/BIMC lowest-OPP diagnostic build ==\n'
NOX_RPM_GPU_BUS_VOTE_PROBE=1 ./build.sh sm6225 release
NOX_GPU_PATH=gcc ./build.sh sm6225 release
NOX_GPU_PATH=power_gcc ./build.sh sm6225 release
NOX_GPU_PATH=gmu ./build.sh sm6225 release
NOX_GPU_PATH=gfx3d ./build.sh sm6225 release
NOX_GPU_PATH=adreno ./build.sh sm6225 release
NOX_GPU_PATH=smmu ./build.sh sm6225 release
NOX_GPU_PATH=cb0 ./build.sh sm6225 release
NOX_GPU_PATH=vm ./build.sh sm6225 release
NOX_GPU_PATH=route ./build.sh sm6225 release

printf '\n== Cargo rejects simultaneous VDDCX probe features ==\n'
if cargo check --target aarch64-unknown-none-softfloat -p nox-kernel \
  --features sm6225,rpm_vddcx_enable_probe,rpm_vddcx_low_svs_probe \
  > build-output/nox-vddcx-exclusive-check.log 2>&1; then
  echo "error: Cargo accepted mutually exclusive VDDCX probes" >&2
  exit 1
fi
grep -q "VDDCX enable-only and LOW_SVS sequence probes are mutually exclusive" \
  build-output/nox-vddcx-exclusive-check.log

printf '\n== Cargo rejects bus votes combined with standalone VDDCX ==\n'
if cargo check --target aarch64-unknown-none-softfloat -p nox-kernel \
  --features sm6225,rpm_gpu_bus_vote_probe,rpm_vddcx_low_svs_probe \
  > build-output/nox-bus-vote-exclusive-check.log 2>&1; then
  echo "error: Cargo accepted bus votes with the standalone LOW_SVS probe" >&2
  exit 1
fi
grep -q "the GPU bus-vote probe is exclusive with standalone VDDCX probes" \
  build-output/nox-bus-vote-exclusive-check.log

printf '\n== Build rejects RPM bus votes with the old GCC bus diagnostic ==\n'
if NOX_RPM_GPU_BUS_VOTE_PROBE=1 NOX_GPU_BUS_PROBE=1 ./build.sh sm6225 release \
  > build-output/nox-bus-vote-build-exclusive-check.log 2>&1; then
  echo "error: build accepted RPM bus votes with the GCC bus diagnostic" >&2
  exit 1
fi
grep -q "the GPU RPM bus-vote probe is exclusive with every other diagnostic" \
  build-output/nox-bus-vote-build-exclusive-check.log

printf '\n== Topaz bounded GPU power diagnostic build ==\n'
NOX_GPU_POWER_PROBE=1 ./build.sh sm6225 release

printf '\n== Topaz bounded GCC GPU bus diagnostic build ==\n'
NOX_GPU_BUS_PROBE=1 ./build.sh sm6225 release

printf '\n== SM6225 graphics and synthetic input ==\n'
./build.sh sm6225_gfxtest debug
python3 -I tools/capture_gfxtest.py

printf '\n== Release graphics with MMU and W^X ==\n'
./build.sh sm6225_gfxtest release
python3 -I tools/capture_gfxtest.py

git diff --check
printf '\nAll host and QEMU checks passed.\n'
