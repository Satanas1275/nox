#!/bin/bash
# Nox Kernel Build Script
# Builds kernel and creates bootable image for Xiaomi Topaz (SM6225)

set -e

TARGET="${1:-qemu_virt}"  # qemu_virt or sm6225
PROFILE="${2:-debug}"     # debug or release
OUTPUT_DIR="build-output"
DTB_PATH="../tapas-mainline-project/staging/kernel/sm6225-xiaomi-topaz.dtb"

echo "=== Nox Kernel Build ==="
echo "Target: $TARGET"
echo "Profile: $PROFILE"
echo ""

# Create output directory
mkdir -p "$OUTPUT_DIR"

# Build kernel
echo "[1/5] Building kernel..."
if [ "$PROFILE" = "release" ]; then
    cargo build --target aarch64-unknown-none -p nox-kernel --features "$TARGET" --release
    KERNEL_ELF="target/aarch64-unknown-none/release/nox-kernel"
    STATICLIB="target/aarch64-unknown-none/release/libnox_kernel.a"
else
    cargo build --target aarch64-unknown-none -p nox-kernel --features "$TARGET"
    KERNEL_ELF="target/aarch64-unknown-none/debug/nox-kernel"
    STATICLIB="target/aarch64-unknown-none/debug/libnox_kernel.a"
fi

# Link kernel with entry.o and linker script
echo "[2/5] Linking kernel..."
ENTRY_OBJ=$(find target/aarch64-unknown-none/*/build -name "entry.o" 2>/dev/null | head -1)
if [ -z "$ENTRY_OBJ" ]; then
    echo "Error: entry.o not found"
    exit 1
fi

aarch64-linux-gnu-ld -T kernel/linker.ld -o "$KERNEL_ELF" "$ENTRY_OBJ" "$STATICLIB"

# Convert to raw binary
echo "[3/5] Converting to raw binary..."
aarch64-linux-gnu-objcopy -O binary "$KERNEL_ELF" "$OUTPUT_DIR/kernel.bin"

# Add ARM64 header
echo "[4/5] Adding ARM64 header..."
python3 << 'PYTHON_EOF'
import struct
import sys

with open('build-output/kernel.bin', 'rb') as f:
    kernel = f.read()

# ARM64 Linux Image header (64 bytes)
code0 = 0x14000005  # b .+0x14
code1 = 0x00000000
text_offset = 0x80000000 if "$TARGET" == "sm6225" else 0x40000000
image_size = len(kernel)
flags = 0x0000000a
res2 = res3 = res4 = 0
magic = 0x644d5241  # "ARM\x64"
res5 = 0

header = struct.pack('<IIQQQQQQII',
    code0, code1, text_offset, image_size, flags,
    res2, res3, res4, magic, res5)

with open('build-output/kernel-with-header.bin', 'wb') as f:
    f.write(header)
    f.write(kernel)

print(f"Kernel size: {len(kernel)} bytes")
PYTHON_EOF

# Create boot.img
if [ "$TARGET" = "sm6225" ]; then
    echo "[5/5] Creating boot.img for fastboot..."

    # Compress kernel
    gzip -9 -c "$OUTPUT_DIR/kernel-with-header.bin" > "$OUTPUT_DIR/kernel.gz"

    # Concatenate with DTB if available
    if [ -f "$DTB_PATH" ]; then
        cat "$OUTPUT_DIR/kernel.gz" "$DTB_PATH" > "$OUTPUT_DIR/kernel.gz-dtb"
        KERNEL_IMG="$OUTPUT_DIR/kernel.gz-dtb"
    else
        echo "Warning: DTB not found at $DTB_PATH"
        KERNEL_IMG="$OUTPUT_DIR/kernel.gz"
    fi

    # Create boot.img v4 (Android 12+)
    mkbootimg \
        --kernel "$KERNEL_IMG" \
        --base 0x80000000 \
        --pagesize 4096 \
        --header_version 4 \
        -o "$OUTPUT_DIR/nox-boot.img"

    echo ""
    echo "=== Build complete ==="
    echo "Boot image: $OUTPUT_DIR/nox-boot.img"
    echo ""
    echo "Flash with:"
    echo "  fastboot boot $OUTPUT_DIR/nox-boot.img"
else
    echo "[5/5] QEMU virt build complete"
    echo ""
    echo "=== Build complete ==="
    echo "Kernel: $KERNEL_ELF"
    echo ""
    echo "Run with:"
    echo "  qemu-system-aarch64 -machine virt,virtualization=on -cpu cortex-a72 -m 1G -nographic -kernel $KERNEL_ELF"
fi
