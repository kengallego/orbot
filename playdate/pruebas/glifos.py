"""Pasa las letras de la app a glifos.h, para que el banco las dibuje. Uso: python3 glifos.py > glifos.h"""
import os, re
from pathlib import Path
from PIL import Image

base = Path(__file__).parent.parent / "Source/fuentes/Orbot"
roobert = Path(os.environ.get("PLAYDATE_SDK_PATH", Path.home() / "Developer/PlaydateSDK")) / "Resources/Fonts/Roobert"
print("typedef struct { int u, ancho; unsigned long long filas[36]; } Glifo;")
fuentes = []
for fuente, w, h in ((base, 22, 22), (roobert / "Roobert-24-Medium", 36, 36), (roobert / "Roobert-10-Bold", 12, 14)):
    texto = Path(f"{fuente}.fnt").read_text("utf8")
    tabla = Image.open(f"{fuente}-table-{w}-{h}.png").convert("RGBA")
    sep = re.search(r"^tracking\s*=\s*(\d+)", texto, re.M)
    letras = [m for l in texto.split("\n") if (m := re.fullmatch(r"(\S|space)\s+(\d+)", l))]
    glifos = []
    for n, m in enumerate(letras):
        x, y = n % (tabla.width // w) * w, n // (tabla.width // w) * h
        pixeles = tabla.crop((x, y, x + w, y + h)).load()
        filas = [sum(1 << (w - 1 - i) for i in range(w) if (p := pixeles[i, j])[3] > 127 and p[0] < 128) for j in range(h)]
        glifos.append((32 if m[1] == "space" else ord(m[1]), m[2], filas))
    nombre = f"glifos{len(fuentes)}"
    print(f"static const Glifo {nombre}[] = {{")
    for u, ancho, filas in sorted(glifos):
        print(f"{{{u},{ancho},{{{','.join(map(str, filas))}}}}},")
    print("};")
    fuentes.append(f"{{{nombre},{len(glifos)},{sep[1] if sep else 0},{w},{h}}}")
print(f"static const struct {{ const Glifo* g; int n, sep, w, h; }} letras[] = {{{','.join(fuentes)}}};")

# El indicador de manivela: globo, texto y 12 cuadros
print("typedef struct { int w, h; const char* p; } Dibujo;\nstatic const Dibujo manivela[] = {")
carpeta = base.parent.parent / "manivela"
giro = Image.open(carpeta / "giro-table-52-38.png").convert("RGBA")
for im in [Image.open(carpeta / f"{n}.png").convert("RGBA") for n in ("globo", "texto")] + [giro.crop((i * 52, 0, i * 52 + 52, 38)) for i in range(12)]:
    datos = "".join(" " if im.getpixel((x, y))[3] < 128 else "#" if im.getpixel((x, y))[0] < 128 else "." for y in range(im.height) for x in range(im.width))
    print(f'{{{im.width},{im.height},"{datos}"}},')
print("};")
