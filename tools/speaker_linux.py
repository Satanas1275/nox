#!/usr/bin/env python3
"""On Topaz Linux, feed the NOX test track only to an active UCM Speaker sink."""
import json
from pathlib import Path
import subprocess
import sys


def speaker(sinks):
    for sink in sinks:
        port = sink.get("active_port", "")
        if isinstance(port, dict):
            port = port.get("name", "")
        if port.lower() in {"speaker", "[out] speaker", "analog-output-speaker"}:
            yield sink["name"]


def main():
    model = Path("/proc/device-tree/model").read_text().rstrip("\0")
    if "Redmi Note 12" not in model:
        sys.exit("This test is for Topaz Linux only")
    sinks = json.loads(subprocess.check_output(["pactl", "-f", "json", "list", "sinks"]))
    names = list(speaker(sinks))
    if len(names) != 1:
        sys.exit("Select the HiFi Speaker output and unplug headphones first")
    source = Path(__file__).resolve().with_name("nox-music-linux-arm64")
    with subprocess.Popen([source], stdout=subprocess.PIPE) as pcm:
        try:
            subprocess.run(["paplay", "--device", names[0], "--raw", "--rate", "48000",
                            "--channels", "2", "--format", "s16le", "--volume", "32768"
                            ], stdin=pcm.stdout, check=True)
        finally:
            pcm.stdout.close()
        if pcm.wait():
            sys.exit("PCM stream interrupted")


if __name__ == "__main__":
    main()
