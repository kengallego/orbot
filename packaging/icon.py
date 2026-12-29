"""Draws the icon of the computer app. Usage: python3 packaging/icon.py (needs Pillow; the .icns, a Mac)"""
import subprocess, tempfile
from pathlib import Path
from PIL import Image, ImageDraw

here = Path(__file__).parent
X = 4
im = Image.new("RGBA", (1024 * X, 1024 * X))
d = ImageDraw.Draw(im)
d.rounded_rectangle([100 * X, 100 * X, 924 * X, 924 * X], 185 * X, fill="white")
mask = im.getchannel("A")
for r, g in ((205, 12), (300, 17), (410, 22), (535, 27)):  # the waves reaching the ball
    d.ellipse([(512 - r) * X, (512 - r) * X, (512 + r) * X, (512 + r) * X], outline="black", width=g * X)
d.ellipse([(512 - 130) * X, (512 - 130) * X, (512 + 130) * X, (512 + 130) * X], fill="black")
im.putalpha(mask)
im = im.resize((1024, 1024), Image.LANCZOS)
im.resize((256, 256), Image.LANCZOS).save(here / "orbot.png")
im.crop((84, 84, 940, 940)).resize((256, 256), Image.LANCZOS).save(here / "orbot.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 256)])
with tempfile.TemporaryDirectory(suffix=".iconset") as t:
    for n in (16, 32, 128, 256, 512):
        im.resize((n, n), Image.LANCZOS).save(f"{t}/icon_{n}x{n}.png")
        im.resize((n * 2, n * 2), Image.LANCZOS).save(f"{t}/icon_{n}x{n}@2x.png")
    subprocess.run(["iconutil", "-c", "icns", t, "-o", here / "orbot.icns"], check=True)
