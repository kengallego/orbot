"""Turns the app's fonts into glyphs.h, so that the bench can draw them. Usage: python3 glyphs.py > glyphs.h"""
import os, re
from pathlib import Path
from PIL import Image

base = Path(__file__).parent.parent / "Source/fonts/Orbot"
roobert = Path(os.environ.get("PLAYDATE_SDK_PATH", Path.home() / "Developer/PlaydateSDK")) / "Resources/Fonts/Roobert"
print("typedef struct { int u, width; unsigned long long rows[36]; } Glyph;")
fonts = []
for font, w, h in ((base, 22, 22), (roobert / "Roobert-24-Medium", 36, 36), (roobert / "Roobert-10-Bold", 12, 14)):
    text = Path(f"{font}.fnt").read_text("utf8")
    table = Image.open(f"{font}-table-{w}-{h}.png").convert("RGBA")
    sep = re.search(r"^tracking\s*=\s*(\d+)", text, re.M)
    entries = [m for l in text.split("\n") if (m := re.fullmatch(r"(\S|space)\s+(\d+)", l))]
    glyphs = []
    for n, m in enumerate(entries):
        x, y = n % (table.width // w) * w, n // (table.width // w) * h
        pixels = table.crop((x, y, x + w, y + h)).load()
        rows = [sum(1 << (w - 1 - i) for i in range(w) if (p := pixels[i, j])[3] > 127 and p[0] < 128) for j in range(h)]
        glyphs.append((32 if m[1] == "space" else ord(m[1]), m[2], rows))
    name = f"glyphs{len(fonts)}"
    print(f"static const Glyph {name}[] = {{")
    for u, width, rows in sorted(glyphs):
        print(f"{{{u},{width},{{{','.join(map(str, rows))}}}}},")
    print("};")
    fonts.append(f"{{{name},{len(glyphs)},{sep[1] if sep else 0},{w},{h}}}")
print(f"static const struct {{ const Glyph* g; int n, sep, w, h; }} fonts[] = {{{','.join(fonts)}}};")

# The crank indicator: bubble, text and 12 frames
print("typedef struct { int w, h; const char* p; } Picture;\nstatic const Picture crank[] = {")
folder = base.parent.parent / "crank"
turn = Image.open(folder / "turn-table-52-38.png").convert("RGBA")
for im in [Image.open(folder / f"{n}.png").convert("RGBA") for n in ("bubble", "text")] + [turn.crop((i * 52, 0, i * 52 + 52, 38)) for i in range(12)]:
    data = "".join(" " if im.getpixel((x, y))[3] < 128 else "#" if im.getpixel((x, y))[0] < 128 else "." for y in range(im.height) for x in range(im.width))
    print(f'{{{im.width},{im.height},"{data}"}},')
print("};")
