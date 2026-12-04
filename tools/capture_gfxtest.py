#!/usr/bin/env python3
"""Boot the SM6225 graphics test and save its physical framebuffer as PNG."""

import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "build-output"
RAW = OUTPUT / "nox-home.bgra"
PNG = OUTPUT / "nox-home.png"
LOG = OUTPUT / "gfxtest-qemu.log"
WIDTH = 1080
HEIGHT = 2400
SIZE = WIDTH * HEIGHT * 4


def png_chunk(kind, data):
    checksum = zlib.crc32(kind + data)
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", checksum)


def main():
    with tempfile.TemporaryDirectory(prefix="gfxtest-qmp-", dir=OUTPUT) as temporary:
        socket_path = Path(temporary) / f"qmp-{os.getpid()}.sock"
        with LOG.open("wb") as log_handle:
            process = subprocess.Popen(
                [
                    "qemu-system-aarch64",
                    "-machine", "virt,virtualization=on",
                    "-cpu", "cortex-a72",
                    "-m", "2G",
                    "-display", "none",
                    "-qmp", f"unix:{socket_path},server=on,wait=off",
                    "-kernel", str(OUTPUT / "nox-kernel-sm6225-gfxtest.elf"),
                ],
                stdout=log_handle,
                stderr=subprocess.STDOUT,
            )
            sock = None
            try:
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    if process.poll() is not None:
                        raise RuntimeError(f"QEMU exited; see {LOG}")
                    try:
                        sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                        sock.connect(str(socket_path))
                        break
                    except OSError:
                        if sock is not None:
                            sock.close()
                        sock = None
                        time.sleep(0.05)
                if sock is None:
                    raise RuntimeError("QMP socket did not become ready")
                sock.settimeout(10)
                stream = sock.makefile("rwb", buffering=0)
                if "QMP" not in json.loads(stream.readline()):
                    raise RuntimeError("Invalid QMP greeting")

                def command(payload):
                    stream.write(json.dumps(payload).encode() + b"\n")
                    while True:
                        response = json.loads(stream.readline())
                        if "error" in response:
                            raise RuntimeError(response["error"])
                        if "return" in response:
                            return response["return"]

                command({"execute": "qmp_capabilities"})
                time.sleep(5)
                result = command({
                    "execute": "human-monitor-command",
                    "arguments": {
                        "command-line": f'pmemsave 0x5c000000 {SIZE} "{RAW}"'
                    },
                })
                if result:
                    raise RuntimeError(f"pmemsave failed: {result}")
                if not RAW.exists():
                    raise RuntimeError("QEMU did not create the framebuffer dump")
                command({"execute": "quit"})
                process.wait(timeout=10)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                if sock is not None:
                    sock.close()

    raw = RAW.read_bytes()
    if len(raw) != SIZE:
        raise RuntimeError(f"Expected {SIZE} framebuffer bytes, got {len(raw)}")
    colors = {raw[index:index + 4] for index in range(0, len(raw), 4)}
    # The production boot console has no gradient and no purple third card.
    if len(colors) < 32 or bytes([0xFF, 0x91, 0xB2, 0xFF]) not in colors:
        raise RuntimeError("Framebuffer does not contain the expected home screen")
    # The graphics-test syscall injects one down/up pair. The orange indicator
    # proves EL0 handled the release and redrew the screen, not just the boot UI.
    if bytes([0x57, 0xC8, 0xFF, 0xFF]) not in colors:
        raise RuntimeError("Injected touch event did not update the home screen")

    rows = []
    for y in range(HEIGHT):
        source = raw[y * WIDTH * 4:(y + 1) * WIDTH * 4]
        rgb = bytearray(WIDTH * 3)
        rgb[0::3] = source[2::4]
        rgb[1::3] = source[1::4]
        rgb[2::3] = source[0::4]
        rows.append(b"\x00" + rgb)

    png = b"\x89PNG\r\n\x1a\n"
    png += png_chunk(b"IHDR", struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0))
    png += png_chunk(b"IDAT", zlib.compress(b"".join(rows), 9))
    png += png_chunk(b"IEND", b"")
    PNG.write_bytes(png)
    print(f"Captured {len(raw)} bytes, {len(colors)} distinct BGRA pixels")
    print(PNG)


if __name__ == "__main__":
    main()
