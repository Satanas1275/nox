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
    data.extend(glyph.getbbox() or (0, 0, 0, 0))
    data.extend(glyph.tobytes())
# Font Awesome 4 by Dave Gandy (OFL 1.1). Rasterized control symbols.
symbols = ImageFont.truetype(os.environ.get("NOX_ICONS", "/usr/share/fonts/opentype/font-awesome/FontAwesome.otf"), 48)
for code in "072 012 1eb 293 048 04b 051 023 24d 186 185 028 0e7 030 240 017 013 1ec 044 254 05a 001".split():
    glyph = Image.new("L", (64, 64))
    ch = chr(0xf000 + int(code, 16))
    l, t, r, b = symbols.getbbox(ch)
    ImageDraw.Draw(glyph).text(((64-l-r)//2, (64-t-b)//2), ch, font=symbols, fill=255)
    data.extend(glyph.tobytes())
out = Path(__file__).resolve().parents[1] / "build-output/desktop.font"
out.parent.mkdir(exist_ok=True)
if not out.exists() or out.read_bytes() != data:
    out.write_bytes(data)
