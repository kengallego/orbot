"""Añade a la letra Roobert del SDK las tildes, eñes y signos que le faltan, y el japonés de DotGothic16 (licencia OFL).

Uso: python3 playdate/fuente.py"""
import os, re, shutil
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

sdk = Path(os.environ.get("PLAYDATE_SDK_PATH", Path.home() / "Developer/PlaydateSDK"))
origen = sdk / "Resources/Fonts/Roobert/Roobert-11-Medium"
destino = Path(__file__).parent / "Source/fuentes/Orbot"
T, NEGRO = 22, (0, 0, 0, 255)

lineas = Path(f"{origen}.fnt").read_text("utf8").split("\n")
tabla = Image.open(f"{origen}-table-22-22.png").convert("RGBA")
columnas, letras, ultima = tabla.width // T, {}, 0
for i, l in enumerate(lineas):
    m = re.fullmatch(r"(\S|space)\s+(\d+)", l)
    if m and m[1] not in letras:
        n = len(letras)
        letras[m[1]] = (tabla.crop((n % columnas * T, n // columnas * T, (n % columnas + 1) * T, (n // columnas + 1) * T)), int(m[2]))
        ultima = i

def pintar(im, x, y, dibujo):
    for j, fila in enumerate(dibujo):
        for i, p in enumerate(fila):
            if p == "#" and 0 <= x + i < T:
                im.putpixel((x + i, y + j), NEGRO)

TILDE = {
    "agudo": ["..##", ".##.", "##.."],
    "grave": ["##..", ".##.", "..##"],
    "circun": ["..##..", ".####.", "##..##"],
    "dieresis": ["##..##", "##..##"],
    "virgulilla": [".##..#", "######", "#..##."],
}

def con_tilde(base, tilde):
    im, ancho = letras[base]
    im, d = im.copy(), TILDE[tilde]
    if base == "i":  # sin punto y con sitio para la tilde
        im = Image.new("RGBA", (T, T))
        ancho = max(4, len(d[0]))
        pintar(im, (ancho - 2) // 2, 6, ["##"] * 11)
    if base.isupper():  # dos filas menos de altura para que quepa encima
        trozos = [(im.crop((0, a, T, b)), y) for a, b, y in ((2, 6, 4), (7, 12, 8), (13, T, 13))]
        im = Image.new("RGBA", (T, T))
        for trozo, y in trozos:
            im.paste(trozo, (0, y))
        if base == "I":
            im2 = Image.new("RGBA", (T, T)); im2.paste(im, (1, 0)); im, ancho = im2, 4
    pintar(im, (ancho - len(d[0]) + 1) // 2, 0 if base.isupper() else 2 if len(d) == 3 else 3, d)
    return im, ancho

def girada(base, baja):
    im, ancho = letras[base]
    nueva = Image.new("RGBA", (T, T))
    nueva.paste(im.crop((0, 2, ancho, 17)).rotate(180), (0, 2 + baja))
    return nueva, ancho

def dibujada(y, filas):
    im = Image.new("RGBA", (T, T))
    pintar(im, 0, y, filas)
    return im, max(map(len, filas))

nuevas = {}
for tilde, pares in {
    "agudo": "aáeéiíoóuúAÁEÉIÍOÓUÚ", "grave": "aàeèiìoòuùAÀEÈOÒ", "circun": "aâeêiîoôuû",
    "dieresis": "aäeëiïoöuüUÜOÖ", "virgulilla": "nñNÑaãoõ",
}.items():
    for base, letra in zip(pares[::2], pares[1::2]):
        nuevas[letra] = con_tilde(base, tilde)
for base, letra in ("cç", "CÇ"):
    im, ancho = letras[base]
    im = im.copy()
    pintar(im, ancho // 2 - 1, 17, ["##.", ".##", "##."])
    nuevas[letra] = im, ancho
nuevas["¿"], nuevas["¡"] = girada("?", 3), girada("!", 3)
comillas = ["..##.##", ".##.##.", "##.##..", "##.##..", ".##.##.", "..##.##"]
nuevas["«"] = dibujada(8, comillas)
nuevas["»"] = dibujada(8, [f[::-1] for f in comillas])
nuevas["—"], nuevas["–"] = dibujada(9, ["#" * 15] * 2), dibujada(9, ["#" * 10] * 2)
nuevas["·"] = dibujada(9, ["##", "##"])
nuevas["•"] = dibujada(8, [".##.", "####", "####", ".##."])
nuevas["º"] = dibujada(2, [".###.", "##.##", "##.##", "##.##", ".###.", ".....", "#####"])
nuevas["ª"] = dibujada(2, [".###.", "...##", ".####", "##.##", ".####", ".....", "#####"])
nuevas["°"] = dibujada(2, [".##.", "#..#", "#..#", ".##."])
nuevas["€"] = dibujada(2, ["....#####", "..#######", ".###....#", ".##......", ".##......", "#######..", "#######..", ".##......",
                           "#######..", "#######..", ".##......", ".##......", ".###....#", "..#######", "....#####"])
nuevas = {k: v for k, v in nuevas.items() if k not in letras}

# Japonés: todo JIS X 0208, es decir, kana, signos y 6355 kanji. Los signos que historial.rs cambia por otros no hacen falta
gotica = ImageFont.truetype(str(Path(__file__).parent / "letra/DotGothic16-Regular.ttf"), 16)
for a in range(0xA1, 0xFF):
    for b in range(0xA1, 0xFF):
        try:
            c = bytes((a, b)).decode("euc_jp")
        except UnicodeDecodeError:
            continue
        if c in letras or c in nuevas or c in "´¨―‐−→⇒" or c.isspace() or 0x370 <= ord(c) < 0x530 or 0x2500 <= ord(c) < 0x2580:
            continue
        trazo = Image.new("1", (T, T))
        ImageDraw.Draw(trazo).text((0, 17), c, font=gotica, fill=1, anchor="ls")
        if not trazo.getbbox():
            continue
        im = Image.new("RGBA", (T, T))
        im.paste(NEGRO, (0, 0), trazo)
        nuevas[c] = im, 16

total = len(letras) + len(nuevas)
ancha = 80
salida = Image.new("RGBA", (ancha * T, -(-total // ancha) * T))
for n, (im, _) in enumerate([*letras.values(), *nuevas.values()]):
    salida.paste(im, (n % ancha * T, n // ancha * T))
lineas[ultima + 1:ultima + 1] = [f"{k}\t{a}" for k, (_, a) in nuevas.items()]
destino.parent.mkdir(exist_ok=True)
salida.save(f"{destino}-table-22-22.png")
Path(f"{destino}.fnt").write_text("\n".join(lineas), "utf8")
shutil.copy(Path(__file__).parent / "letra/OFL.txt", destino.parent / "DotGothic16-OFL.txt")
print(f"{len(nuevas)} signos nuevos en {destino}.fnt")
