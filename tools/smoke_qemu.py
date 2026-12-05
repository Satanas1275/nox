#!/usr/bin/env python3
"""Boot QEMU and require the freestanding EL0 init messages."""

from pathlib import Path
import os
import selectors
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "build-output"
LOG = OUTPUT / "qemu-smoke.log"
REQUIRED = (
    b"RUST: physical heap allocation OK",
    b"RUST: entering embedded init at EL0",
    b"NOX-INIT: Rust userspace running in EL0",
    b"NOX-INIT: SVC write and yield are operational",
    b"NOX-INIT: user pointer validation passed",
)


def main():
    with LOG.open("wb") as log:
        process = subprocess.Popen(
            [
                "qemu-system-aarch64",
                "-machine", "virt,virtualization=on",
                "-cpu", "cortex-a72",
                "-m", "1G",
                "-nographic",
                "-kernel", str(OUTPUT / "nox-kernel-qemu.elf"),
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
        assert process.stdout is not None
        selector = selectors.DefaultSelector()
        selector.register(process.stdout, selectors.EVENT_READ)
        output = bytearray()
        deadline = time.monotonic() + 15
        try:
            while time.monotonic() < deadline:
                if all(message in output for message in REQUIRED):
                    print("QEMU boot, heap, EL0 entry and SVC checks passed")
                    return
                if process.poll() is not None:
                    break
                for key, _ in selector.select(timeout=0.1):
                    chunk = os.read(key.fileobj.fileno(), 4096)
                    if not chunk:
                        break
                    output.extend(chunk)
            raise RuntimeError(f"QEMU smoke test failed or timed out; see {LOG}")
        finally:
            log.write(output)
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
            selector.close()


if __name__ == "__main__":
    main()
