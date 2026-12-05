#!/usr/bin/env python3
"""Verify that init's code and mutable BSS retain distinct ELF permissions."""

from pathlib import Path
import subprocess
import sys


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

    print("Init ELF layout passed: RX text/rodata, RW data/BSS")


if __name__ == "__main__":
    main()
