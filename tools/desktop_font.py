"""Generate a small coverage atlas from an installed font. No fonts in git."""
from pathlib import Path
import os
from PIL import Image, ImageDraw, ImageFont

path = os.environ.get("NOX_FONT", "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf")
font = ImageFont.truetype(path, 46)
data = bytearray()
for code in range(32, 127):
    glyph = Image.new("L", (64, 64))
    ImageDraw.Draw(glyph).text((3, 48), chr(code), font=font, anchor="ls", fill=255)
    data.append(round(font.getlength(chr(code))))
    data.extend(glyph.tobytes())
out = Path(__file__).resolve().parents[1] / "build-output/desktop.font"
out.parent.mkdir(exist_ok=True)
if not out.exists() or out.read_bytes() != data:
    out.write_bytes(data)
