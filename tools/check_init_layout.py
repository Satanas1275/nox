#!/usr/bin/env python3
"""Verify init ELF permissions and its early physical-memory budget."""

from pathlib import Path
import subprocess
import sys


# VIG0 and fullscreen DMA0 reserve 48 MiB of the 64 MiB early heap. Leave ample
# room for init's stack, loader temporaries and future small subsystems.
MAX_INIT_ALLOCATION_BYTES = 4 * 1024 * 1024
PAGE_SIZE = 4096


def allocation_size(vaddr, memsz):
    if memsz == 0:
        return 0
    mapped_size = (vaddr & (PAGE_SIZE - 1)) + memsz
    pages = (mapped_size + PAGE_SIZE - 1) // PAGE_SIZE
    return PAGE_SIZE * (1 << (pages - 1).bit_length())


def main():
    path = Path(sys.argv[1] if len(sys.argv) > 1 else "build-output/nox-init.elf")
    output = subprocess.check_output(
        ["aarch64-linux-gnu-readelf", "-lW", str(path)], text=True
    )
    loads = [line.split() for line in output.splitlines() if line.strip().startswith("LOAD ")]
    if len(loads) != 2:
        raise RuntimeError(f"Expected two init LOAD segments, found {len(loads)}")

    permissions = ["".join(fields[6:-1]) for fields in loads]
    if permissions != ["RE", "RW"]:
        raise RuntimeError(f"Unsafe or unexpected init segment permissions: {permissions}")
    if any("W" in flags and "E" in flags for flags in permissions):
        raise RuntimeError("An init LOAD segment is simultaneously writable and executable")

    allocations = [
        allocation_size(int(fields[2], 16), int(fields[5], 16)) for fields in loads
    ]
    total = sum(allocations)
    if total > MAX_INIT_ALLOCATION_BYTES:
        raise RuntimeError(
            f"Init needs {total} bytes of buddy allocations; "
            f"the early-init budget is {MAX_INIT_ALLOCATION_BYTES}"
        )

    print(
        "Init ELF layout passed: RX text/rodata, RW data/BSS; "
        f"buddy allocation budget {total}/{MAX_INIT_ALLOCATION_BYTES} bytes"
    )


if __name__ == "__main__":
    main()
