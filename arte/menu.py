"""Logo y fondo del menú principal de Minecraft. Con --maqueta dibuja cómo queda."""
import sys
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFont

R = Path(__file__).resolve().parent.parent
UI, SAL = R / "crates/launcher/ui", R / "arte/menu"
LETRA = str(UI / "fuentes/Silkscreen-Bold.ttf")
ROJO, CIAN = (226, 38, 48, 255), (62, 196, 240, 255)


def texto(t, celda, junta=0):
    """Texto en cuadritos exactos: se dibuja chico y se agranda sin suavizar."""
    f = ImageFont.truetype(LETRA, 8)
    x, partes = 0, []
    for c in t:
        partes.append((x, c))
        x += round(f.getlength(c)) - junta
    m = Image.new("L", (x + 4, 12), 0)
    d = ImageDraw.Draw(m)
    d.fontmode = "1"
    for px, c in partes:
        d.text((px, 0), c, font=f, fill=255)
    m = m.crop(m.getbbox())
    return m.resize((m.width * celda, m.height * celda), Image.NEAREST)


def pinta(lienzo, mascara, xy, color):
    lienzo.paste(Image.new("RGBA", mascara.size, color), xy, mascara)


def logo():
    L = Image.new("RGBA", (1024, 198), (0, 0, 0, 0))
    m = texto("ZAZAZINES", 17, 1)
    x, y = 192, (198 - m.height) // 2 - 4
    if x + m.width > 1010:
        raise SystemExit(f"no cabe: {m.width}")
    for dx in range(-7, 8, 7):
        for dy in range(-7, 22, 7):
            pinta(L, m, (x + dx, y + dy), (10, 10, 16, 255))
    pinta(L, m, (x, y + 10), (112, 118, 138, 255))
    pinta(L, m, (x, y), (255, 255, 255, 255))
    # Los dos colores de los lentes, como una imagen 3D.
    izq = ImageChops.subtract(m, ImageChops.offset(m, 5, 0))
    der = ImageChops.subtract(m, ImageChops.offset(m, -5, 0))
    pinta(L, izq, (x, y), ROJO)
    pinta(L, der, (x, y), CIAN)
    cara = Image.open(UI / "img/cara.png").convert("RGBA").resize((160, 160), Image.NEAREST)
    L.alpha_composite(cara, (4, (198 - 160) // 2))
    return L


def fondo():
    return Image.open(UI / "img/escena.jpg").convert("RGB").resize((1920, 1080), Image.LANCZOS)


def maqueta(F, L):
    e = 4
    M = F.convert("RGBA")
    d = ImageDraw.Draw(M)
    f = ImageFont.truetype(LETRA, 32)
    x, y, w, h = LOGO
    M.alpha_composite(L.resize((w * e, h * e), Image.LANCZOS), (x * e, y * e))
    fs = ImageFont.truetype(LETRA, 32)
    d.text((LEMA[0] * e + 4, LEMA[1] * e + 4), "Derrótalos a todos.", font=fs, fill=(63, 63, 0))
    d.text((LEMA[0] * e, LEMA[1] * e), "Derrótalos a todos.", font=fs, fill=(255, 255, 0))
    for t, bx, by, bw in [("Un jugador", 140, 115, 200), ("Multijugador", 140, 139, 200), ("Mods", 140, 163, 98), ("Realms", 242, 163, 98), ("Opciones", 140, 199, 98), ("Salir", 242, 199, 98)]:
        d.rectangle([bx * e, by * e, (bx + bw) * e, (by + 20) * e], fill=(110, 110, 110), outline=(0, 0, 0), width=4)
        d.text(((bx + bw / 2) * e, (by + 10) * e), t, font=f, fill="white", anchor="mm")
    for i, t in enumerate(["Host", "Social", "Wardrobe", "Pictures", "Settings", "Account"]):
        by = 97 + 24 * i
        capa = Image.new("RGBA", M.size, (0, 0, 0, 0))
        ImageDraw.Draw(capa).rectangle([392 * e, by * e, 472 * e, (by + 20) * e], fill=(40, 40, 44, 235), outline=(0, 0, 0, 255), width=4)
        M.alpha_composite(capa)
        ImageDraw.Draw(M).text((398 * e, (by + 10) * e), t, font=f, fill="white", anchor="lm")
    return M.convert("RGB")


LOGO = (12, 20, 264, 51)
LEMA = (62, 74)

SAL.mkdir(exist_ok=True)
F, L = fondo(), logo()
F.save(SAL / "fondo.jpg", quality=90)
L.save(SAL / "logo.png", optimize=True)
if "--maqueta" in sys.argv:
    maqueta(F, L).save(sys.argv[-1])
