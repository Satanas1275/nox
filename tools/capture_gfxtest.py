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


def write_png(raw, path):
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
    path.write_bytes(png)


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
                def capture(phase, ready):
                    # Software rendering under TCG is slower than the synthetic
                    # input sequence. Wait for observable frame states instead of
                    # assuming that a fixed number of seconds means down or up.
                    deadline = time.monotonic() + 30
                    dump = OUTPUT / f"nox-home-{phase}.bgra"
                    while time.monotonic() < deadline:
                        if process.poll() is not None:
                            raise RuntimeError(f"QEMU exited; see {LOG}")
                        dump.unlink(missing_ok=True)
                        result = command({
                            "execute": "human-monitor-command",
                            "arguments": {
                                "command-line": f'pmemsave 0x5c000000 {SIZE} "{dump}"'
                            },
                        })
                        if result:
                            raise RuntimeError(f"pmemsave failed: {result}")
                        if not dump.exists():
                            raise RuntimeError("QEMU did not create the framebuffer dump")
                        raw = dump.read_bytes()
                        if len(raw) == SIZE and ready(raw):
                            return raw
                        time.sleep(0.1)
                    raise RuntimeError(f"Timed out waiting for the {phase} touch frame")

                orange = bytes([0x57, 0xC8, 0xFF, 0xFF])
                white = bytes([0xFF, 0xF4, 0xEE, 0xFF])
                panel = bytes([0x29, 0x1C, 0x13, 0xFF])
                cyan = bytes([0xE8, 0xD6, 0x59, 0xFF])
                green = bytes([0x9A, 0xD9, 0x55, 0xFF])

                def pixel(raw, x, y):
                    offset = (y * WIDTH + x) * 4
                    return raw[offset:offset + 4]

                def is_active(raw):
                    # This pixel is background in glyph 2 and white in glyph 0
                    # of the CONTACTS counter. Never mistake the success screen
                    # for an active two-contact frame, even on a faster host.
                    return (
                        orange in raw
                        and pixel(raw, 378, 216) == white
                        and pixel(raw, 276, 2184) != white
                    )

                def released(raw):
                    # The last synthetic report puts IDs 3 and 7 at these exact
                    # coordinates. Their white centers must be gone on release;
                    # orange alone is also used by the two active contact markers.
                    return (
                        orange in raw
                        and pixel(raw, 378, 216) == white
                        and pixel(raw, 276, 2184) == white
                        and pixel(raw, 540, 2060) != white
                        and pixel(raw, 760, 1870) != white
                        and all(pixel(raw, 200, y) == panel for y in (1845, 2055))
                    )

                def is_system(raw):
                    # The System detail page has a green accent at this fixed
                    # location. The home header never uses green there.
                    return pixel(raw, 70, 214) == green and pixel(raw, 276, 2184) == white

                def is_scrolled(raw):
                    # After the final drag, the cyan scroll thumb covers this
                    # point and the synthetic contacts have all been released.
                    return pixel(raw, 1042, 1690) == cyan and pixel(raw, 276, 2184) == white

                # Exercise multitouch, card activation, back navigation and scroll.
                active = capture("active", is_active)
                raw = capture("released", released)
                system = capture("system", is_system)
                scrolled = capture("scrolled", is_scrolled)
                RAW.write_bytes(raw)
                command({"execute": "quit"})
                process.wait(timeout=10)
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait()
                if sock is not None:
                    sock.close()

    active = (OUTPUT / "nox-home-active.bgra").read_bytes()
    raw = (OUTPUT / "nox-home-released.bgra").read_bytes()
    system = (OUTPUT / "nox-home-system.bgra").read_bytes()
    scrolled = (OUTPUT / "nox-home-scrolled.bgra").read_bytes()
    RAW.write_bytes(raw)
    if any(len(frame) != SIZE for frame in (raw, active, system, scrolled)):
        raise RuntimeError("QEMU framebuffer dumps have the wrong size")
    colors = {raw[index:index + 4] for index in range(0, len(raw), 4)}
    active_colors = {active[index:index + 4] for index in range(0, len(active), 4)}
    # The production boot console has no gradient and no purple third card.
    if len(colors) < 32 or bytes([0xFF, 0x91, 0xB2, 0xFF]) not in colors:
        raise RuntimeError("Framebuffer does not contain the expected home screen")
    # The orange success indicator proves that the synthetic release completed
    # a drag and redrew the screen, rather than leaving a contact stuck active.
    if bytes([0x57, 0xC8, 0xFF, 0xFF]) not in colors:
        raise RuntimeError("Injected drag release did not update the home screen")
    # While active, orange contact markers must appear above the ordinary panel
    # color. They must disappear after both contacts are released.
    if bytes([0x57, 0xC8, 0xFF, 0xFF]) not in active_colors:
        raise RuntimeError("Synthetic multitouch contacts were not rendered")
    for y in (1845, 2055):
        offset = y * WIDTH * 4 + 200 * 4
        if raw[offset:offset + 4] != bytes([0x29, 0x1C, 0x13, 0xFF]):
            raise RuntimeError("The released action panel did not return to idle")

    write_png(raw, PNG)
    write_png(system, OUTPUT / "nox-system.png")
    write_png(scrolled, OUTPUT / "nox-scrolled.png")
    print(f"Captured four shell states, {len(colors)} distinct released-frame pixels")
    print(PNG)


if __name__ == "__main__":
    main()
