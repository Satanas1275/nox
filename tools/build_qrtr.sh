#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p build-output
rustc --edition=2024 --test kernel/src/arch/aarch64/drivers/qrtr.rs -o build-output/qrtr-tests
build-output/qrtr-tests
rustc --edition=2024 --target aarch64-unknown-none-softfloat -C opt-level=s -C panic=abort -C relocation-model=static -C link-arg=-z -C link-arg=max-page-size=65536 tools/qrtr_inventory.rs -o build-output/nox-qrtr-linux-arm64
rustc --edition=2024 --target aarch64-unknown-none-softfloat -C opt-level=s -C panic=abort -C relocation-model=static -C link-arg=-z -C link-arg=max-page-size=65536 --cfg query_services tools/qrtr_inventory.rs -o build-output/nox-radio-linux-arm64
