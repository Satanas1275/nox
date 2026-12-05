#!/usr/bin/env python3
"""Verify that kernel ELF load segments separate RX text from RW data."""

from pathlib import Path
import subprocess
import sys


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: check_kernel_layout.py KERNEL_ELF")
    path = Path(sys.argv[1])
    output = subprocess.check_output(
        ["aarch64-linux-gnu-readelf", "-lW", str(path)], text=True
    )
    loads = [line.split() for line in output.splitlines() if line.strip().startswith("LOAD ")]
    if len(loads) != 2:
        raise RuntimeError(f"Expected two kernel LOAD segments, found {len(loads)}")

    permissions = ["".join(fields[6:-1]) for fields in loads]
    if permissions != ["RE", "RW"]:
        raise RuntimeError(f"Unsafe or unexpected kernel segment permissions: {permissions}")
    if any("W" in flags and "E" in flags for flags in permissions):
        raise RuntimeError("A kernel LOAD segment is simultaneously writable and executable")

    print("Kernel ELF layout passed: RX text/rodata, RW data/BSS/reserved memory")


if __name__ == "__main__":
    main()
