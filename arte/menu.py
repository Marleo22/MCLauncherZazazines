"""Menú principal de Minecraft: logo, fondo y diseño de FancyMenu.

    python3 arte/menu.py [--modpack BossesWorldBeta.zip] [--maqueta salida.png]

El diseño parte del menú de Bosses World; las frases están en menu/frases.txt.
"""
import argparse
import json
import re
import zipfile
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


ESPADA = """
.........aa
........aba
.......aba.
......aba..
.c...aba...
.cc.aba....
..ccba.....
...cc......
..d.cc.....
.d...c.....
d.........."""
TINTAS = {"a": (240, 244, 250), "b": (170, 186, 206), "c": (214, 158, 52), "d": (150, 98, 52)}


def boton(ancho, cara, borde, luz, labio, orillas=None):
    """Dos cuadritos por punto de Minecraft, con las esquinas cortadas."""
    w, h = ancho * 2, 40
    B = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(B)

    def caja(x0, y0, x1, y1, c):
        d.rectangle([x0, y0, x1 - 1, y1 - 1], fill=c)

    caja(2, 0, w - 2, h, borde)
    caja(0, 2, w, h - 2, borde)
    caja(2, 2, w - 2, h - 2, labio)
    caja(2, 2, w - 2, h - 6, cara)
    caja(2, 2, w - 2, 4, luz)
    if orillas:
        caja(0, 2, 4, h - 2, orillas[0])
        caja(w - 4, 2, w, h - 2, orillas[1])
    return B


def cuadro(nombre, i):
    return Image.open(UI / f"img/{nombre}.png").convert("RGBA").crop((40 * i, 0, 40 * i + 40, 22))


def botones():
    noche, hondo = (10, 10, 16, 255), (22, 24, 36, 255)
    rojo = dict(cara=(202, 30, 40, 255), borde=noche, luz=(240, 92, 98, 255), labio=(118, 12, 20, 255))
    vivo = dict(cara=(232, 48, 58, 255), borde=(255, 255, 255, 255), luz=(255, 140, 144, 255), labio=(150, 20, 28, 255))
    gris = dict(cara=(38, 41, 60, 240), borde=noche, luz=(66, 71, 100, 255), labio=hondo)
    claro = dict(cara=(56, 61, 88, 250), borde=noche, luz=(98, 106, 146, 255), labio=hondo, orillas=(ROJO, CIAN))
    b = {
        "multi": boton(200, **rojo), "multi-encima": boton(200, **vivo),
        "largo": boton(200, **gris), "largo-encima": boton(200, **claro),
        "corto": boton(98, **gris), "corto-encima": boton(98, **claro),
    }
    queso = Image.open(UI / "img/queso.png").convert("RGBA")
    # La rata va por el queso; al pasar el mouse ya llegó.
    b["multi"].alpha_composite(cuadro("ratita-corre", 1), (12, 10))
    b["multi"].alpha_composite(queso, (366, 19))
    b["multi-encima"].alpha_composite(cuadro("ratita-come", 1), (336, 10))
    espada = Image.new("RGBA", (11, 11), (0, 0, 0, 0))
    for y, fila in enumerate(ESPADA.split()):
        for x, c in enumerate(fila):
            if c in TINTAS:
                espada.putpixel((x, y), (*TINTAS[c], 255))
    espada = espada.resize((22, 22), Image.NEAREST)
    for n in ("largo", "largo-encima"):
        b[n].alpha_composite(espada, (14, 7))
    return b


BOTONES = {
    "mc_titlescreen_multiplayer_button": "multi",
    "mc_titlescreen_singleplayer_button": "largo",
    "forge_titlescreen_mods_button": "corto",
    "mc_titlescreen_realms_button": "corto",
    "mc_titlescreen_options_button": "corto",
    "mc_titlescreen_quit_button": "corto",
}


def maqueta(F, L, frase, B, encima):
    e = 4
    M = F.convert("RGBA")
    d = ImageDraw.Draw(M)
    f = ImageFont.truetype(LETRA, 32)
    x, y, w, h = LOGO
    M.alpha_composite(L.resize((w * e, h * e), Image.LANCZOS), (x * e, y * e))
    t = Image.new("RGBA", (1100, 90), (0, 0, 0, 0))
    dt = ImageDraw.Draw(t)
    fs = ImageFont.truetype(str(UI / "fuentes/Rubik-Bold.ttf"), 42)
    dt.text((554, 49), frase, font=fs, fill=(63, 63, 0), anchor="mm")
    dt.text((550, 45), frase, font=fs, fill=(255, 255, 0), anchor="mm")
    t = t.rotate(-GIRO, Image.BICUBIC, expand=True)
    x, y, w, _ = FRASE
    M.alpha_composite(t, (max(0, (x + w // 2) * e - t.width // 2), y * e + 20 - t.height // 2))
    for i, (t, bx, by, bw) in enumerate([("Un jugador", 140, 115, 200), ("Multijugador", 140, 139, 200), ("Mods", 140, 163, 98), ("Realms", 242, 163, 98), ("Opciones", 140, 199, 98), ("Salir", 242, 199, 98)]):
        n = ("largo", "multi", "corto", "corto", "corto", "corto")[i] + ("-encima" if i in encima else "")
        M.alpha_composite(B[n].resize((bw * e, 20 * e), Image.NEAREST), (bx * e, by * e))
        fb = ImageFont.truetype(str(UI / "fuentes/Rubik-Bold.ttf"), 36)
        d.text(((bx + bw / 2) * e + 4, (by + 9.5) * e + 4), t, font=fb, fill=(20, 20, 26), anchor="mm")
        d.text(((bx + bw / 2) * e, (by + 9.5) * e), t, font=fb, fill="white", anchor="mm")
    for i, t in enumerate(["Host", "Social", "Wardrobe", "Pictures", "Settings", "Account"]):
        by = 97 + 24 * i
        capa = Image.new("RGBA", M.size, (0, 0, 0, 0))
        ImageDraw.Draw(capa).rectangle([392 * e, by * e, 472 * e, (by + 20) * e], fill=(40, 40, 44, 235), outline=(0, 0, 0, 255), width=4)
        M.alpha_composite(capa)
        ImageDraw.Draw(M).text((398 * e, (by + 10) * e), t, font=f, fill="white", anchor="lm")
    return M.convert("RGB")


LOGO = (12, 20, 264, 51)
FRASE = (112, 80, 100, 23)
GIRO = -4
CADA = 8



def diseno(zip_):
    t = zipfile.ZipFile(zip_).read("overrides/config/fancymenu/customization/tewst44.txt").decode()
    en = "/config/fancymenu/assets/"

    def cambia(t, donde, **v):
        """Cambia propiedades solo en el bloque que contiene `donde`."""
        a = t.rindex("{\n", 0, t.index(donde))
        b = t.index("\n}", a)
        bloque = t[a:b]
        for k, x in v.items():
            bloque, n = re.subn(rf"(?m)^  {k} = .*$", lambda _: f"  {k} = {x}", bloque)
            assert n == 1, (donde, k, n)
        return t[:a] + bloque + t[b:]

    def lugar(r):
        return dict(zip(("x", "y", "width", "height"), r))

    t = t.replace("\r\n", "\n")
    t = cambia(t, "[source:local]test2.jpg", image_path=f"[source:local]{en}zaza-fondo.jpg")
    t = cambia(t, "[source:local]bossespng.png", source=f"[source:local]{en}zaza-logo.png", **lugar(LOGO))
    frases = '{"placeholder":"randomtext","values":{"source":"%szaza-frases.txt","interval":"%d"}}' % (en, CADA)
    t = cambia(t, "source = Defeat them all.", source=frases, rotation=f"{GIRO}.0", scale="1.2", **lugar(FRASE))
    for quien, b in BOTONES.items():
        linea = f"  instance_identifier = {quien}\n"
        assert t.count(linea) == 1, quien
        t = t.replace(linea, linea + f"  backgroundnormal = [source:local]{en}zaza-{b}.png\n  backgroundhovered = [source:local]{en}zaza-{b}-encima.png\n")
    return t


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--modpack")
    p.add_argument("--maqueta")
    p.add_argument("--frase", default=(SAL / "frases.txt").read_text(encoding="utf-8").splitlines()[0])
    p.add_argument("--encima", type=int, nargs="*", default=[])
    a = p.parse_args()
    F, L = fondo(), logo()
    F.save(SAL / "fondo.jpg", quality=90)
    L.save(SAL / "logo.png", optimize=True)
    B = botones()
    for n, i in B.items():
        i.save(SAL / f"{n}.png", optimize=True)
    van = {f: f"config/fancymenu/assets/zaza-{f}" for f in ["fondo.jpg", "logo.png", "frases.txt", *(f"{n}.png" for n in B)]}
    van["menu.txt"] = "config/fancymenu/customization/tewst44.txt"
    (SAL / "archivos.json").write_text(json.dumps(van, indent=2) + "\n")
    if a.modpack:
        (SAL / "menu.txt").write_text(diseno(a.modpack), encoding="utf-8", newline="\n")
    if a.maqueta:
        maqueta(F, L, a.frase, B, a.encima).save(a.maqueta)
