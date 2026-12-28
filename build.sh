#!/bin/bash
# Build the Nox kernel and, for SM6225, a fastboot-bootable Android image.

set -euo pipefail

ROOT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
cd "$ROOT_DIR"

TARGET="${1:-qemu_virt}"  # qemu_virt, sm6225, or sm6225_gfxtest
PROFILE="${2:-debug}"     # debug or release
OUTPUT_DIR="$ROOT_DIR/build-output"
BOOT_REF="${BOOT_REF:--}"

if [[ "$TARGET" != "qemu_virt" && "$TARGET" != "sm6225" && "$TARGET" != "sm6225_gfxtest" ]]; then
    echo "Usage: $0 [qemu_virt|sm6225|sm6225_gfxtest] [debug|release]" >&2
    exit 2
fi
if [[ "$PROFILE" != "debug" && "$PROFILE" != "release" ]]; then
    echo "Usage: $0 [qemu_virt|sm6225|sm6225_gfxtest] [debug|release]" >&2
    exit 2
fi

if [[ "${NOX_OVERLAY_FULLSCREEN:-0}" == "1" ]]; then
    # The full-screen ARGB variant uses the same exclusive halting diagnostic.
    NOX_OVERLAY_PROBE=1
fi
mkdir -p "$OUTPUT_DIR"
echo "=== Nox Kernel Build ==="
echo "Target: $TARGET"
echo "Profile: $PROFILE"

KERNEL_FEATURE="$TARGET"
if [[ "$TARGET" == "sm6225_gfxtest" ]]; then
    KERNEL_FEATURE="gfx_test"
fi
CARGO_ARGS=(build --target aarch64-unknown-none-softfloat -p nox-kernel --features "$KERNEL_FEATURE")
BASE_ARG_COUNT=${#CARGO_ARGS[@]}
INIT_ARGS=(build --target aarch64-unknown-none-softfloat -p nox-init)
if [[ "${NOX_DPU_COMPOSITOR:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the DPU compositor is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" ]]; then
        echo "error: choose either DMA0 shell composition or another DMA0 diagnostic" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features dpu_compositor)
fi
case "${NOX_GPU_PATH:-}" in
    "") ;;
    gcc|power_gcc|gmu|gfx3d|adreno|smmu|cb0|vm|route|sqe|preflight|submit|resolve|desktop|system|mixer|pad|motion|present|zap|write|roq)
        if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" ]]; then
            echo "error: choose a GPU path or the standalone RPM vote probe" >&2
            exit 2
        fi
        if [[ "$NOX_GPU_PATH" == sqe || "$NOX_GPU_PATH" == submit || "$NOX_GPU_PATH" == resolve || "$NOX_GPU_PATH" == write || "$NOX_GPU_PATH" == roq || "$NOX_GPU_PATH" == preflight || "$NOX_GPU_PATH" == desktop || "$NOX_GPU_PATH" == system || "$NOX_GPU_PATH" == mixer || "$NOX_GPU_PATH" == pad || "$NOX_GPU_PATH" == motion || "$NOX_GPU_PATH" == present || "$NOX_GPU_PATH" == zap ]]; then
            export NOX_SQE_FILE="$ROOT_DIR/../tapas-mainline-project/staging/firmware/usr/lib/firmware/qcom/a630_sqe.fw"
            echo "413dbae60f122fe682a7c5500cb8788a6c0427b4c0b76abd6b08bb8061a10129  $NOX_SQE_FILE" | sha256sum --check
        fi
        if [[ "$NOX_GPU_PATH" == preflight || "$NOX_GPU_PATH" == desktop || "$NOX_GPU_PATH" == system || "$NOX_GPU_PATH" == mixer || "$NOX_GPU_PATH" == pad || "$NOX_GPU_PATH" == motion || "$NOX_GPU_PATH" == present || "$NOX_GPU_PATH" == zap ]]; then
            zap_dir="$(dirname "$NOX_SQE_FILE")/sm6225/XIAOMI/TAPAS"
            export NOX_ZAP_MDT="$zap_dir/a610_zap.mdt"
            export NOX_ZAP_SEGMENT="$zap_dir/a610_zap.b02"
            echo "9fbae0811e093cb1ae41815e8c9d735b1f29de548267b60e12a8ee6acfe31dd2  $NOX_ZAP_MDT" | sha256sum --check
            echo "84c657996f3ec60a90d0c7223faad9b0700074fe00dc55596e0d3ba69b914d33  $NOX_ZAP_SEGMENT" | sha256sum --check
        fi
        if [[ "$NOX_GPU_PATH" == desktop ]]; then
            python3 tools/desktop_font.py
            python3 tools/desktop_music.py
            export NOX_ADSP="$OUTPUT_DIR/topaz-adsp.bin"
            cat "$zap_dir"/adsp.{mdt,b{02..10},b{12..35}} > "$NOX_ADSP"
            echo "42d3b870b40b2c12d616087b3fb8f2271f386a7dbd321fa746d2fa735373b312  $NOX_ADSP" | sha256sum --check
            export NOX_DESKTOP_PCM="$OUTPUT_DIR/desktop.pcm"
            export NOX_DESKTOP_FONT="$OUTPUT_DIR/desktop.font"
        fi
        NOX_RPM_GPU_BUS_VOTE_PROBE=1
        CARGO_ARGS+=(--features "rpm_gpu_${NOX_GPU_PATH}_probe")
        ;;
    *) echo "error: NOX_GPU_PATH must be gcc, power_gcc, gmu, gfx3d, adreno, smmu, cb0, vm, route, sqe, preflight, submit, resolve, desktop, system, mixer, pad, motion, present, zap, write or roq" >&2; exit 2 ;;
esac
if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the GPU RPM bus-vote probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_RPM_VDDCX_LOW_SVS_PROBE:-0}" == "1" || "${NOX_RPM_VDDCX_ENABLE_PROBE:-0}" == "1" || "${NOX_RPM_HANDSHAKE_PROBE:-0}" == "1" || "${NOX_RPM_PROBE:-0}" == "1" || "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the GPU RPM bus-vote probe is exclusive with every other diagnostic" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features rpm_gpu_bus_vote_probe)
fi
if [[ "${NOX_RPM_VDDCX_LOW_SVS_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the VDDCX LOW_SVS probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" || "${NOX_RPM_VDDCX_ENABLE_PROBE:-0}" == "1" || "${NOX_RPM_HANDSHAKE_PROBE:-0}" == "1" || "${NOX_RPM_PROBE:-0}" == "1" || "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the VDDCX LOW_SVS probe is exclusive with every other diagnostic" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features rpm_vddcx_low_svs_probe)
fi
if [[ "${NOX_RPM_VDDCX_ENABLE_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the VDDCX enable probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" || "${NOX_RPM_HANDSHAKE_PROBE:-0}" == "1" || "${NOX_RPM_PROBE:-0}" == "1" || "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the VDDCX enable probe is exclusive with every other diagnostic" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features rpm_vddcx_enable_probe)
fi
if [[ "${NOX_RPM_HANDSHAKE_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the RPM handshake probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" || "${NOX_RPM_PROBE:-0}" == "1" || "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the RPM handshake probe is exclusive with every other diagnostic" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features rpm_handshake_probe)
fi
if [[ "${NOX_RPM_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the read-only RPM probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" || "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the read-only RPM probe is exclusive with DPU, GPUCC, bus, power and SCM diagnostics" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features rpm_probe)
fi
if [[ "${NOX_GPU_POWER_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the bounded GPU power probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the bounded GPU power probe is exclusive with DPU, read-only GPUCC, bus and SCM diagnostics" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features gpu_power_probe)
fi
if [[ "${NOX_GPU_BUS_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the bounded GPU bus probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPUCC_PROBE:-0}" == "1" || "${NOX_GPU_POWER_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the bounded GPU bus probe is exclusive with DPU, read-only GPUCC, power and SCM diagnostics" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features gpu_bus_probe)
fi
if [[ "${NOX_GPUCC_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the read-only GPUCC probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" || "${NOX_GPU_BUS_PROBE:-0}" == "1" || "${NOX_SCM_PROBE:-0}" == "1" ]]; then
        echo "error: the read-only GPUCC probe is exclusive with DPU, bus and SCM diagnostics" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features gpucc_probe)
fi
if [[ "${NOX_SCM_PROBE:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: the query-only SCM probe is only valid for physical sm6225" >&2
        exit 2
    fi
    if [[ "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" || "${NOX_DPU_COMPOSITOR:-0}" == "1" ]]; then
        echo "error: the query-only SCM probe is exclusive with DPU diagnostics" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features scm_probe)
fi
if [[ "$PROFILE" == "release" ]]; then
    BASE_ARG_COUNT=$((BASE_ARG_COUNT+1))
    CARGO_ARGS+=(--release)
    INIT_ARGS+=(--release)
fi
if [[ "${NOX_HEAP_FB_PROBE:-0}" == "1" && ( "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ) ]]; then
    echo "error: choose either the halting heap probe or the EL0 DPU shell" >&2
    exit 2
fi
if [[ "${NOX_OVERLAY_PROBE:-0}" == "1" ]]; then
    if [[ "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
        echo "error: the overlay probe is exclusive with other DPU write diagnostics" >&2
        exit 2
    fi
fi
if [[ "${NOX_DPU_PROBE:-0}" == "1" || "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
    if [[ "$TARGET" != "sm6225" ]]; then
        echo "error: DPU probes are only valid for the physical sm6225 target" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features dpu_probe)
fi
if [[ "${NOX_DPU_SHADOW_PROBE:-0}" == "1" || "${NOX_DPU_COMMIT_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features dpu_shadow_probe)
fi
if [[ "${NOX_DPU_COMMIT_PROBE:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features dpu_commit_probe)
fi
if [[ "${NOX_SMMU_PROBE:-0}" == "1" || "${NOX_HEAP_FB_PROBE:-0}" == "1" || "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_OVERLAY_PROBE:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features smmu_probe)
fi
if [[ "${NOX_OVERLAY_PROBE:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features overlay_probe)
fi
if [[ "${NOX_OVERLAY_FULLSCREEN:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features overlay_fullscreen)
fi
if [[ "${NOX_HEAP_FB_PROBE:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features heap_fb_probe)
fi
if [[ "${NOX_DPU_FLIP:-0}" == "1" || "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features dpu_flip)
fi
if [[ "${NOX_DPU_OVERLAY:-0}" == "1" ]]; then
    CARGO_ARGS+=(--features dpu_overlay)
fi

if [[ "${NOX_RAM_SHELL:-0}" == 1 ]]; then
    if [[ "$TARGET" != sm6225 || "${#CARGO_ARGS[@]}" != "$BASE_ARG_COUNT" ]]; then
        echo "RAM shell needs standalone sm6225" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features ram_shell)
fi

if [[ "${NOX_TOPAZ_INVENTORY:-0}" == 1 ]]; then
    if [[ "$TARGET" != sm6225 || "${#CARGO_ARGS[@]}" != "$BASE_ARG_COUNT" ]]; then
        echo "Inventory needs standalone sm6225" >&2
        exit 2
    fi
    CARGO_ARGS+=(--features topaz_inventory)
fi

echo "[0/5] Building freestanding userspace init..."
cargo "${INIT_ARGS[@]}"
cp "$ROOT_DIR/target/aarch64-unknown-none-softfloat/$PROFILE/nox-init" "$OUTPUT_DIR/nox-init.elf"
python3 -I tools/check_init_layout.py "$OUTPUT_DIR/nox-init.elf"

echo "[1/5] Building Rust kernel..."
cargo "${CARGO_ARGS[@]}"
STATICLIB="$ROOT_DIR/target/aarch64-unknown-none-softfloat/$PROFILE/libnox_kernel.a"
KERNEL_ELF="$ROOT_DIR/target/aarch64-unknown-none-softfloat/$PROFILE/nox-kernel"

echo "[2/5] Assembling entry and linking kernel..."
ENTRY_OBJ="$OUTPUT_DIR/entry-$TARGET.o"
ASM_ARGS=()
if [[ "$TARGET" != "qemu_virt" ]]; then
    ASM_ARGS+=(--defsym SM6225=1)
    if [[ "$TARGET" == "sm6225" ]]; then
        # Topaz ABL places this v4 image at 0x70080000. Absolute Rust vtable
        # pointers must match that address; PC-relative boot code alone is not
        # sufficient. Measured from both the boot stack and CONSOLE pointer.
        KERNEL_BASE="${KERNEL_BASE:-0x70080000}"
    else
        KERNEL_BASE="${KERNEL_BASE:-0x80000000}"
    fi
else
    KERNEL_BASE="${KERNEL_BASE:-0x40000000}"
fi
# Assemble here rather than searching target/: this cannot accidentally pick a
# stale entry.o built for the other target during a feature switch.
aarch64-linux-gnu-as "${ASM_ARGS[@]}" \
    kernel/src/arch/aarch64/entry.S -o "$ENTRY_OBJ"
aarch64-linux-gnu-ld --build-id=none -T kernel/linker.ld \
    --defsym=KERNEL_BASE="$KERNEL_BASE" \
    -o "$KERNEL_ELF" "$ENTRY_OBJ" "$STATICLIB"
if [[ "${NOX_DPU_COMPOSITOR:-0}" == "1" ]] && ! grep -aFq "Preparing guarded double-buffered DMA0 UI layer" "$KERNEL_ELF"; then
    echo "error: dpu_compositor was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_RPM_GPU_BUS_VOTE_PROBE:-0}" == "1" ]] && ! grep -aFq "RPM VDDCX + EBI + BIMC lowest-OPP votes; seven ACKs maximum" "$KERNEL_ELF"; then
    echo "error: rpm_gpu_bus_vote_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_RPM_VDDCX_LOW_SVS_PROBE:-0}" == "1" ]] && ! grep -aFq "RPM VDDCX enable + LOW_SVS active/sleep; three ACKs maximum" "$KERNEL_ELF"; then
    echo "error: rpm_vddcx_low_svs_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_RPM_VDDCX_ENABLE_PROBE:-0}" == "1" ]] && ! grep -aFq "RPM VDDCX active enable only; msg_id=1; 1000 ms ACK bound" "$KERNEL_ELF"; then
    echo "error: rpm_vddcx_enable_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_RPM_HANDSHAKE_PROBE:-0}" == "1" ]] && ! grep -aFq "RPM GLINK handshake only; 1000 polls per phase" "$KERNEL_ELF"; then
    echo "error: rpm_handshake_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_RPM_PROBE:-0}" == "1" ]] && ! grep -aFq "RPM message-RAM inventory; 66 reads maximum" "$KERNEL_ELF"; then
    echo "error: rpm_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_GPU_POWER_PROBE:-0}" == "1" ]] && ! grep -aFq "GPU CX/GX cold power-up; GPUCC writes only" "$KERNEL_ELF"; then
    echo "error: gpu_power_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_GPU_BUS_PROBE:-0}" == "1" ]] && ! grep -aFq "GPU GPLL0/GCC bus stage; GCC writes only" "$KERNEL_ELF"; then
    echo "error: gpu_bus_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_GPUCC_PROBE:-0}" == "1" ]] && ! grep -aFq "GPUCC inventory complete; no clocks or domains changed" "$KERNEL_ELF"; then
    echo "error: gpucc_probe was requested but its kernel path is absent" >&2
    exit 1
fi
if [[ "${NOX_SCM_PROBE:-0}" == "1" ]] && ! grep -aFq "SCM query inventory complete; no secure state changed" "$KERNEL_ELF"; then
    echo "error: scm_probe was requested but its kernel path is absent" >&2
    exit 1
fi
python3 -I tools/check_kernel_layout.py "$KERNEL_ELF"

# There is no FP/SIMD state in the current exception frames. Fail the build if
# a toolchain change ever reintroduces auto-vectorized kernel instructions.
# Match instruction operands only. Inline data can contain text like "v6 socket".
# Consume the whole disassembly so pipefail cannot hide a match via SIGPIPE.
if aarch64-linux-gnu-objdump -d "$KERNEL_ELF" | grep -E $'^[[:space:]]*[[:xdigit:]]+:\t[[:xdigit:]]{8} *\t[^\t]+\t.*\\b(q[0-9]+|v[0-9]+)\\b' >/dev/null; then
    echo "error: FP/SIMD instructions found in a kernel without vector context switching" >&2
    exit 1
fi

echo "[3/5] Converting to raw ARM64 Image..."
aarch64-linux-gnu-objcopy -O binary "$KERNEL_ELF" "$OUTPUT_DIR/kernel.bin"
# entry.S embeds the 64-byte ARM64 Image header at offset zero.
cp "$OUTPUT_DIR/kernel.bin" "$OUTPUT_DIR/kernel-with-header.bin"
echo "Kernel size: $(stat -c %s "$OUTPUT_DIR/kernel.bin") bytes"

if [[ "$TARGET" == "sm6225" ]]; then
    echo "[4/5] Compressing kernel..."
    gzip -9 -c "$OUTPUT_DIR/kernel-with-header.bin" > "$OUTPUT_DIR/kernel.gz"

    echo "[5/5] Creating direct Topaz v4 boot image..."
    python3 -I mkboot_ref.py \
        "$OUTPUT_DIR/kernel-with-header.bin" "$BOOT_REF" "$OUTPUT_DIR/nox-boot.img"
    cp "$KERNEL_ELF" "$OUTPUT_DIR/nox-kernel-sm6225.elf"
    echo
    echo "Boot without flashing:"
    echo "  fastboot boot $OUTPUT_DIR/nox-boot.img"
elif [[ "$TARGET" == "sm6225_gfxtest" ]]; then
    echo "[4/5] Skipping Android boot image and SDHCI for graphics test"
    echo "[5/5] SM6225 framebuffer test build complete"
    cp "$KERNEL_ELF" "$OUTPUT_DIR/nox-kernel-sm6225-gfxtest.elf"
    echo
    echo "Run with 2 GiB RAM (kernel is linked at 0x80000000):"
    echo "  qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a72 -m 2G -display none -kernel $OUTPUT_DIR/nox-kernel-sm6225-gfxtest.elf"
else
    echo "[4/5] Skipping Android boot image"
    echo "[5/5] QEMU virt build complete"
    cp "$KERNEL_ELF" "$OUTPUT_DIR/nox-kernel-qemu.elf"
    echo
    echo "Run with:"
    echo "  qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a72 -m 1G -nographic -kernel $OUTPUT_DIR/nox-kernel-qemu.elf"
fi
