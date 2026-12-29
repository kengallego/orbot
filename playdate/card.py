"""Draws Orbot's card, icon and launch image. Usage: python3 playdate/card.py (needs Pillow)

The first "O" of the name is the app's ball at rest; in the list, the icon is that same ball."""
import math
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

here = Path(__file__).parent / "Source/launcher"
X = 8  # drawn at 8× and reduced to pure black and white
FRAMES = 24
FONT = ImageFont.truetype("/System/Library/Fonts/Avenir Next.ttc", 84 * X, index=0)  # Bold

def canvas(w, h):
    im = Image.new("L", (w * X, h * X), 255)
    return im, ImageDraw.Draw(im)

def disc(d, x, y, r):
    d.ellipse([(x - r) * X, (y - r) * X, (x + r) * X, (y + r) * X], fill=0)

def blob(d, x, y, r, wobble, t):
    p = []
    for i in range(180):
        a = i * math.tau / 180
        k = r * (1 + wobble * (math.sin(2 * a + t) + 0.8 * math.sin(3 * a - t)))
        p.append(((x + math.cos(a) * k) * X, (y + math.sin(a) * k) * X))
    d.polygon(p, fill=0)

def save(im, path, invert=False):
    w, h = im.width // X, im.height // X
    im = im.resize((w, h), Image.LANCZOS).point(lambda v: 255 if (v > 127) != invert else 0)
    path.parent.mkdir(parents=True, exist_ok=True)
    im.convert("1").save(path)

def ball(d, x, y, r, sway, t):
    """t: moment of the loop, from 0 to 1; None is the still image."""
    if t is None:
        disc(d, x, y, r)
    else:
        f = math.tau * t
        blob(d, x, y, r + sway * math.sin(f), 0.022, f)

def card(t=None):
    im, d = canvas(350, 155)
    r, gap = 41, 9
    width = 2 * r + gap + d.textlength("rbot", font=FONT) / X
    x, base = (350 - width) / 2, 155 / 2 + r - 1
    d.text(((x + 2 * r + gap) * X, base * X), "rbot", font=FONT, fill=0, anchor="ls")
    ball(d, x + r, base - r + 1, r, 2, t)
    return im

def icon(t=None):
    im, d = canvas(32, 32)
    ball(d, 16, 16, 13, 1.3, t)  # at this size the sway of the card would not be visible
    return im

for name, drawing in (("card", card), ("icon", icon)):
    save(drawing(), here / f"{name}.png")
    save(drawing(), here / f"{name}-pressed.png", invert=True)
    for i in range(FRAMES):
        save(drawing(i / FRAMES), here / f"{name}-highlighted/{i + 1}.png")
    (here / f"{name}-highlighted/animation.txt").write_text("frames = " + ", ".join(f"{i + 1}x2" for i in range(FRAMES)) + "\n")

im, d = canvas(400, 240)  # same as the first instant of the app
disc(d, 200, 104, 16)
save(im, here / "launchImage.png")
