"""Dibuja la tarjeta, el icono y la imagen de carga de Orbot. Uso: python3 playdate/tarjeta.py (necesita Pillow)

La primera «O» del nombre es la bola de la app en reposo; en la lista, el icono es esa misma bola."""
import math
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

aqui = Path(__file__).parent / "Source/lanzador"
X = 8  # se dibuja a 8× y se pasa a blanco y negro puro
CUADROS = 24
LETRA = ImageFont.truetype("/System/Library/Fonts/Avenir Next.ttc", 84 * X, index=0)  # Bold

def lienzo(w, h):
    im = Image.new("L", (w * X, h * X), 255)
    return im, ImageDraw.Draw(im)

def disco(d, x, y, r):
    d.ellipse([(x - r) * X, (y - r) * X, (x + r) * X, (y + r) * X], fill=0)

def blob(d, x, y, r, onda, t):
    p = []
    for i in range(180):
        a = i * math.tau / 180
        k = r * (1 + onda * (math.sin(2 * a + t) + 0.8 * math.sin(3 * a - t)))
        p.append(((x + math.cos(a) * k) * X, (y + math.sin(a) * k) * X))
    d.polygon(p, fill=0)

def guardar(im, ruta, invertir=False):
    w, h = im.width // X, im.height // X
    im = im.resize((w, h), Image.LANCZOS).point(lambda v: 255 if (v > 127) != invertir else 0)
    ruta.parent.mkdir(parents=True, exist_ok=True)
    im.convert("1").save(ruta)

def bola(d, x, y, r, vaiven, t):
    """t: momento del bucle, de 0 a 1; None es la imagen quieta."""
    if t is None:
        disco(d, x, y, r)
    else:
        f = math.tau * t
        blob(d, x, y, r + vaiven * math.sin(f), 0.022, f)

def tarjeta(t=None):
    im, d = lienzo(350, 155)
    r, hueco = 41, 9
    ancho = 2 * r + hueco + d.textlength("rbot", font=LETRA) / X
    x, base = (350 - ancho) / 2, 155 / 2 + r - 1
    d.text(((x + 2 * r + hueco) * X, base * X), "rbot", font=LETRA, fill=0, anchor="ls")
    bola(d, x + r, base - r + 1, r, 2, t)
    return im

def icono(t=None):
    im, d = lienzo(32, 32)
    bola(d, 16, 16, 13, 1.3, t)  # a este tamaño el vaivén de la tarjeta no se vería
    return im

for nombre, dibujo in (("card", tarjeta), ("icon", icono)):
    guardar(dibujo(), aqui / f"{nombre}.png")
    guardar(dibujo(), aqui / f"{nombre}-pressed.png", invertir=True)
    for i in range(CUADROS):
        guardar(dibujo(i / CUADROS), aqui / f"{nombre}-highlighted/{i + 1}.png")
    (aqui / f"{nombre}-highlighted/animation.txt").write_text("frames = " + ", ".join(f"{i + 1}x2" for i in range(CUADROS)) + "\n")

im, d = lienzo(400, 240)  # igual que el primer instante de la app
disco(d, 200, 104, 16)
guardar(im, aqui / "launchImage.png")
