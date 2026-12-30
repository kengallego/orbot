"""Adds to the SDK's Roobert font the accents, ñ and marks it lacks, Cyrillic drawn to match,
the Japanese from DotGothic16 and the Chinese and Korean from Unifont (both OFL licence).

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
    "breve": ["##..##", ".####."],
    "dot": ["##", "##"],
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
    "acute": "aáeéiíoóuúAÁEÉIÍOÓUÚcćnńsśzźCĆNŃSŚZŹ", "grave": "aàeèiìoòuùAÀEÈIÌOÒUÙ",
    "circumflex": "aâeêiîoôuûAÂEÊIÎOÔUÛ",
    "diaeresis": "aäeëiïoöuüyÿAÄEËIÏUÜOÖ", "tilde": "nñNÑaãoõAÃOÕ",
    "breve": "gğGĞ", "dot": "zżZŻIİ",
}.items():
    for base, letter in zip(pairs[::2], pairs[1::2]):
        added[letter] = with_accent(base, accent)
for base, letter in ("cç", "CÇ", "sş", "SŞ"):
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
for base, letter in ("aą", "eę", "AĄ", "EĘ"):
    im, width = glyphs[base]
    im = im.copy()
    paint(im, width - 5, 17, ["..##", ".##.", ".###"])
    added[letter] = im, width
im = Image.new("RGBA", (T, T))
paint(im, 0, 6, ["##"] * 11)
added["ı"] = im, 2
for base, letter, x, y, slash in (("l", "ł", 0, 8, ["....##", "..####", "####..", "##...."]), ("L", "Ł", 0, 7, ["......##", "....####", "..####..", "####....", "##......"])):
    im, width = Image.new("RGBA", (T, T)), glyphs[base][1] + 2
    im.paste(glyphs[base][0].crop((0, 0, T - 2, T)), (2, 0))
    paint(im, x, y, slash)
    added[letter] = im, width
added["ß"] = drawn(2, ["..####..", ".######.", "##....##", "##....##", "##....##", "##...##.", "##.###..", "##.###..", "##...##.", "##....##", "##....##",
                       "##....##", "##....##", "##.####.", "##.###.."])
added["œ"] = drawn(6, ["..####...####..", ".######.######.", "###..#####..##.", "##....###....##", "##....#########", "##....#########", "##....###......",
                       "##....###....##", "###..#####..###", ".######.######.", "..####...####.."])
added["Œ"] = drawn(2, ["...#############", ".###############", ".###...##.......", "###....##.......", "##.....##.......", "##.....##.......", "##.....########.",
                       "##.....########.", "##.....##.......", "##.....##.......", "##.....##.......", "###....##.......", ".###...##.......", ".###############",
                       "...#############"])

# Cyrillic: the letters it shares with Latin and the rest drawn, capitals from row 2 and the others from row 6
def mirrored(base):
    im, width = glyphs[base]
    new = Image.new("RGBA", (T, T))
    new.paste(im.crop((0, 0, width, T)).transpose(Image.Transpose.FLIP_LEFT_RIGHT), (0, 0))
    return new, width

for latin, letter in ("AА", "BВ", "EЕ", "KК", "MМ", "HН", "OО", "PР", "CС", "TТ", "XХ", "aа", "eе", "oо", "pр", "cс", "yу", "xх", "3З"):
    added[letter] = glyphs[latin]
added["Ё"], added["ё"] = added["Ë"], added["ë"]
added["И"], added["Я"] = mirrored("N"), mirrored("R")
for base, letter, bar, x in (("C", "Э", "#######", 5), ("c", "э", "######", 3)):
    im, width = mirrored(base)
    paint(im, x, 9 if letter == "Э" else 10, [bar] * 2)
    added[letter] = im, width

def bars(height, width, stems, across, tail=0):  # letters made of vertical stems and horizontal bars: (row, from, to)
    rows = [["."] * (width + 2 * bool(tail)) for _ in range(height + tail)]
    for x, a, b in stems:
        for y in range(a, b):
            rows[y][x] = rows[y][x + 1] = "#"
    for y, a, b in across:
        for x in range(a, b):
            rows[y][x] = rows[y + 1][x] = "#"
    if tail:
        for y in range(height - 2, height + tail):
            rows[y][width] = rows[y][width + 1] = "#"
    return drawn(2 if height == 15 else 6, ["".join(f) for f in rows])

for letters, h, w, wide in (("ГПЦШЩ", 15, 11, 15), ("гпцшщ", 11, 9, 13)):
    m = h // 2
    added[letters[0]] = bars(h, w - 2, [(0, 0, h)], [(0, 0, w - 2)])
    added[letters[1]] = bars(h, w, [(0, 0, h), (w - 2, 0, h)], [(0, 0, w)])
    added[letters[2]] = bars(h, w, [(0, 0, h), (w - 2, 0, h)], [(h - 2, 0, w)], 3)
    stems = [(0, 0, h), (wide // 2 - 1 + (wide % 2 == 0), 0, h), (wide - 2, 0, h)]
    added[letters[3]] = bars(h, wide, stems, [(h - 2, 0, wide)])
    added[letters[4]] = bars(h, wide, stems, [(h - 2, 0, wide)], 3)
added["н"] = bars(11, 9, [(0, 0, 11), (7, 0, 11)], [(4, 0, 9)])
added["т"] = bars(11, 8, [(3, 0, 11)], [(0, 0, 8)])

def with_bowl(height, bowl, before=0, after=0, top=False):  # Ь and its relatives: the bowl takes the lower part
    a = height - len(bowl)
    rows = ["." * before + "##" + "." * (len(bowl[0]) - 2) for _ in range(a)] + ["." * before + f for f in bowl]
    if before:
        rows[:2] = ["#" * (before + 2) + "." * (len(bowl[0]) - 2)] * 2
    if top:
        rows[:2] = ["#" * (len(bowl[0]) - 1) + "."] * 2
    if after:
        rows = [f + "." * after + "##" for f in rows]
    return drawn(2 if height == 15 else 6, rows)

LARGE = ["########..", "#########.", "##.....###", "##......##", "##......##", "##......##", "##.....###", "#########.", "########.."]
SMALL = ["#######.", "########", "##....##", "##....##", "##....##", "########", "#######."]
added["Б"], added["Ь"] = with_bowl(15, LARGE, top=True), with_bowl(15, LARGE)
added["Ъ"], added["Ы"] = with_bowl(15, LARGE, before=3), with_bowl(15, LARGE, after=2)
added["ь"], added["ъ"], added["ы"] = with_bowl(11, SMALL), with_bowl(11, SMALL, before=3), with_bowl(11, SMALL, after=2)

DRAWN = {
    "Д": ["...########..", "...########..", *["...##....##.."] * 5, *["..##.....##.."] * 4, ".##......##..", ".##......##..", "#############", "#############",
          "##.........##", "##.........##", "##.........##"],
    "Ж": ["##.....##.....##", "###....##....###", ".##....##....##.", ".###...##...###.", "..###..##..###..", "...###.##.###...", "....########....",
          "....########....", "...###.##.###...", "..###..##..###..", "..##...##...##..", ".###...##...###.", ".##....##....##.", "###....##....###",
          "##.....##.....##"],
    "Л": ["...#########", "...#########", *["...##.....##"] * 7, *["..###.....##"] * 2, "..##......##", ".###......##", "###.......##", "##........##"],
    "У": ["##.......##", "##.......##", "###.....###", ".##.....##.", ".###...###.", "..##...##..", "..###.###..", "...##.##...", "...#####...", "....###....",
          "....###....", "....##.....", "...###.....", ".####......", ".###......."],
    "Ф": [".......##.......", "....########....", "..############..", ".###...##...###.", "###....##....###", *["##.....##.....##"] * 5, "###....##....###",
          ".###...##...###.", "..############..", "....########....", ".......##......."],
    "Ч": [*["##.......##"] * 6, "###......##", ".##########", "..#########", *[".........##"] * 6],
    "Ю": ["##.....####....", "##...########..", "##..###....###.", "##..##......##.", "##.###......###", "##.##........##", "##.##........##",
          "#####........##", "#####........##", "##.##........##", "##.###......###", "##..##......##.", "##..###....###.", "##...########..", "##.....####...."],
    "б": ["......###", "..######.", ".####....", "###......", "##.####..", "########.", "###...###", *["##.....##"] * 4, "##.....##", "###...###", ".#######.",
          "..#####.."],
    "в": ["#######..", "########.", "##....##.", "##....##.", "#######..", "########.", "##.....##", "##.....##", "##.....##", "########.", "#######.."],
    "д": ["..#######..", "..#######..", *["..##...##.."] * 4, *[".##....##.."] * 3, "###########", "###########", "##.......##", "##.......##"],
    "ж": ["##....##....##", ".##...##...##.", ".###..##..###.", "..###.##.###..", "...########...", "....######....", "...########...", "..###.##.###..",
          ".###..##..###.", ".##...##...##.", "##....##....##"],
    "з": ["..####..", ".######.", "##....##", "......##", "...####.", "...####.", "......##", "......##", "##....##", ".######.", "..####.."],
    "и": ["##.....##", "##....###", "##....###", "##...####", "##..##.##", "##..##.##", "##.##..##", "####...##", "###....##", "###....##", "##.....##"],
    "к": ["##....###", "##...###.", "##..###..", "##.###...", "#####....", "#####....", "##.###...", "##..###..", "##...###.", "##....###", "##.....##"],
    "л": ["..#######", "..#######", *["..##...##"] * 5, ".###...##", ".##....##", "###....##", "##.....##"],
    "м": ["##.......##", "###.....###", "###.....###", "####...####", "####...####", "##.##.##.##", "##.##.##.##", "##..###..##", "##..###..##", "##...#...##",
          "##.......##"],
    "ф": [*["......##......"] * 3, "......##......", "..##########..", ".############.", "###...##...###", *["##....##....##"] * 5, "###...##...###",
          ".############.", "..##########..", *["......##......"] * 3],
    "ч": [*["##.....##"] * 4, "###....##", ".########", "..#######", *[".......##"] * 4],
    "ю": ["##....####..", "##..########", "##.###...###", "##.##.....##", "#####.....##", "#####.....##", "##.##.....##", "##.##.....##", "##.###...###",
          "##..########", "##....####.."],
    "я": ["..#######", ".########", "##.....##", "##.....##", "##.....##", ".########", "..#######", "...##..##", "..##...##", ".##....##", "##.....##"],
}
for letter, rows in DRAWN.items():
    added[letter] = drawn(2 if letter.isupper() or letter in "бф" else 6, rows)
for base, letter in ("ий", "ИЙ"):
    im, width = added[base]
    if base == "И":  # two rows shorter so that it fits on top, as in with_accent
        new = Image.new("RGBA", (T, T))
        for piece, y in ((im.crop((0, 2, T, 6)), 4), (im.crop((0, 7, T, 12)), 8), (im.crop((0, 13, T, T)), 13)):
            new.paste(piece, (0, y))
        im = new
    im = im.copy()
    paint(im, (width - 6) // 2, 0 if base == "И" else 3, ACCENTS["breve"])
    added[letter] = im, width
added = {k: v for k, v in added.items() if k not in glyphs}

def from_font(name, characters):
    font = ImageFont.truetype(str(Path(__file__).parent / "font" / name), 16)
    for c in characters:
        if c in glyphs or c in added or c in "´¨―‐−→⇒" or c.isspace() or 0x370 <= ord(c) < 0x530 or 0x2500 <= ord(c) < 0x2580:
            continue
        stroke = Image.new("1", (T, T))
        ImageDraw.Draw(stroke).text((0, 17), c, font=font, fill=1, anchor="ls")
        if stroke.getbbox():
            im = Image.new("RGBA", (T, T))
            im.paste(BLACK, (0, 0), stroke)
            added[c] = im, 16

def charset(encoding, first, last):  # those of a national standard
    for a in range(first, last):
        for b in range(0xA1, 0xFF):
            try:
                yield bytes((a, b)).decode(encoding)
            except UnicodeDecodeError:
                pass

# The marks history.rs replaces with others are not needed
from_font("DotGothic16-Regular.ttf", charset("euc_jp", 0xA1, 0xFF))  # JIS X 0208: kana, marks and 6355 kanji
from_font("Unifont.otf", charset("gb2312", 0xB0, 0xF8))  # the simplified Chinese characters that Japanese lacks
from_font("Unifont.otf", charset("euc_kr", 0xB0, 0xC9))  # the 2350 usual syllables of Korean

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
shutil.copy(Path(__file__).parent / "font/Unifont-OFL.txt", target.parent)
print(f"{len(added)} new characters in {target}.fnt")
