"""Adds to the SDK's Roobert font the accents, ñ and marks it lacks, and the Japanese from DotGothic16 (OFL licence).

Usage: python3 playdate/font.py"""
import os, re, shutil
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

sdk = Path(os.environ.get("PLAYDATE_SDK_PATH", Path.home() / "Developer/PlaydateSDK"))
source = sdk / "Resources/Fonts/Roobert/Roobert-11-Medium"
target = Path(__file__).parent / "Source/fonts/Orbot"
T, BLACK = 22, (0, 0, 0, 255)

lines = Path(f"{source}.fnt").read_text("utf8").split("\n")
table = Image.open(f"{source}-table-22-22.png").convert("RGBA")
columns, glyphs, last = table.width // T, {}, 0
for i, l in enumerate(lines):
    m = re.fullmatch(r"(\S|space)\s+(\d+)", l)
    if m and m[1] not in glyphs:
        n = len(glyphs)
        glyphs[m[1]] = (table.crop((n % columns * T, n // columns * T, (n % columns + 1) * T, (n // columns + 1) * T)), int(m[2]))
        last = i

def paint(im, x, y, drawing):
    for j, row in enumerate(drawing):
        for i, p in enumerate(row):
            if p == "#" and 0 <= x + i < T:
                im.putpixel((x + i, y + j), BLACK)

ACCENTS = {
    "acute": ["..##", ".##.", "##.."],
    "grave": ["##..", ".##.", "..##"],
    "circumflex": ["..##..", ".####.", "##..##"],
    "diaeresis": ["##..##", "##..##"],
    "tilde": [".##..#", "######", "#..##."],
}

def with_accent(base, accent):
    im, width = glyphs[base]
    im, d = im.copy(), ACCENTS[accent]
    if base == "i":  # without the dot and with room for the accent
        im = Image.new("RGBA", (T, T))
        width = max(4, len(d[0]))
        paint(im, (width - 2) // 2, 6, ["##"] * 11)
    if base.isupper():  # two rows shorter so that it fits on top
        pieces = [(im.crop((0, a, T, b)), y) for a, b, y in ((2, 6, 4), (7, 12, 8), (13, T, 13))]
        im = Image.new("RGBA", (T, T))
        for piece, y in pieces:
            im.paste(piece, (0, y))
        if base == "I":
            im2 = Image.new("RGBA", (T, T)); im2.paste(im, (1, 0)); im, width = im2, 4
    paint(im, (width - len(d[0]) + 1) // 2, 0 if base.isupper() else 2 if len(d) == 3 else 3, d)
    return im, width

def rotated(base, drop):
    im, width = glyphs[base]
    new = Image.new("RGBA", (T, T))
    new.paste(im.crop((0, 2, width, 17)).rotate(180), (0, 2 + drop))
    return new, width

def drawn(y, rows):
    im = Image.new("RGBA", (T, T))
    paint(im, 0, y, rows)
    return im, max(map(len, rows))

added = {}
for accent, pairs in {
    "acute": "aáeéiíoóuúAÁEÉIÍOÓUÚ", "grave": "aàeèiìoòuùAÀEÈOÒ", "circumflex": "aâeêiîoôuû",
    "diaeresis": "aäeëiïoöuüUÜOÖ", "tilde": "nñNÑaãoõ",
}.items():
    for base, letter in zip(pairs[::2], pairs[1::2]):
        added[letter] = with_accent(base, accent)
for base, letter in ("cç", "CÇ"):
    im, width = glyphs[base]
    im = im.copy()
    paint(im, width // 2 - 1, 17, ["##.", ".##", "##."])
    added[letter] = im, width
added["¿"], added["¡"] = rotated("?", 3), rotated("!", 3)
quotes = ["..##.##", ".##.##.", "##.##..", "##.##..", ".##.##.", "..##.##"]
added["«"] = drawn(8, quotes)
added["»"] = drawn(8, [f[::-1] for f in quotes])
added["—"], added["–"] = drawn(9, ["#" * 15] * 2), drawn(9, ["#" * 10] * 2)
added["·"] = drawn(9, ["##", "##"])
added["•"] = drawn(8, [".##.", "####", "####", ".##."])
added["º"] = drawn(2, [".###.", "##.##", "##.##", "##.##", ".###.", ".....", "#####"])
added["ª"] = drawn(2, [".###.", "...##", ".####", "##.##", ".####", ".....", "#####"])
added["°"] = drawn(2, [".##.", "#..#", "#..#", ".##."])
added["€"] = drawn(2, ["....#####", "..#######", ".###....#", ".##......", ".##......", "#######..", "#######..", ".##......",
                           "#######..", "#######..", ".##......", ".##......", ".###....#", "..#######", "....#####"])
added = {k: v for k, v in added.items() if k not in glyphs}

# Japanese: all of JIS X 0208, that is, kana, marks and 6355 kanji. The marks history.rs replaces with others are not needed
gothic = ImageFont.truetype(str(Path(__file__).parent / "font/DotGothic16-Regular.ttf"), 16)
for a in range(0xA1, 0xFF):
    for b in range(0xA1, 0xFF):
        try:
            c = bytes((a, b)).decode("euc_jp")
        except UnicodeDecodeError:
            continue
        if c in glyphs or c in added or c in "´¨―‐−→⇒" or c.isspace() or 0x370 <= ord(c) < 0x530 or 0x2500 <= ord(c) < 0x2580:
            continue
        stroke = Image.new("1", (T, T))
        ImageDraw.Draw(stroke).text((0, 17), c, font=gothic, fill=1, anchor="ls")
        if not stroke.getbbox():
            continue
        im = Image.new("RGBA", (T, T))
        im.paste(BLACK, (0, 0), stroke)
        added[c] = im, 16

total = len(glyphs) + len(added)
wide = 80
output = Image.new("RGBA", (wide * T, -(-total // wide) * T))
for n, (im, _) in enumerate([*glyphs.values(), *added.values()]):
    output.paste(im, (n % wide * T, n // wide * T))
lines[last + 1:last + 1] = [f"{k}\t{a}" for k, (_, a) in added.items()]
target.parent.mkdir(exist_ok=True)
output.save(f"{target}-table-22-22.png")
Path(f"{target}.fnt").write_text("\n".join(lines), "utf8")
shutil.copy(Path(__file__).parent / "font/OFL.txt", target.parent / "DotGothic16-OFL.txt")
print(f"{len(added)} new characters in {target}.fnt")
