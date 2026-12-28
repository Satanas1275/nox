"""Decode the local test track for NOX's integer-only audio path."""
from pathlib import Path
import os, subprocess, tempfile
base = Path(__file__).resolve().parents[1]
src = Path(os.environ.get("NOX_TRACK", base.parent / "TakeOnMe.mp3"))
out = base / "build-output" / "desktop.pcm"
out.parent.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
    pcm = Path(tmp) / "track.pcm"
    if src.is_file():
        subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-xerror", "-i", str(src),
                        "-map", "0:a:0", "-ac", "1", "-ar", "24000", "-f", "s16le", str(pcm)], check=True)
        if not 48000 <= pcm.stat().st_size <= 16*1024*1024:
            raise ValueError("Track must fit in the 16 MiB media budget")
    elif "NOX_TRACK" in os.environ:
        raise FileNotFoundError(src)
    else:
        pcm.touch()
    pcm.replace(out)
print("Local PCM bytes", out.stat().st_size)
