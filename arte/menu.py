"""Menú principal de Minecraft: logo, fondo y diseño de FancyMenu.

    python3 arte/menu.py [--modpack BossesWorldBeta.zip] [--maqueta salida.png]

El diseño parte del menú de Bosses World; las frases están en menu/frases.txt.
"""
import argparse
import io
import json
import re
import struct
import zipfile
import zlib
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFont, ImageOps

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


# Medidas de la escena original, de 1536 x 864.
CHISPAS = [(236, 38), (337, 234), (73, 436), (266, 539), (376, 605), (728, 602), (811, 336), (1437, 369), (1495, 520), (1341, 589), (152, 370), (64, 766)]
FUEGOS = [(163, 515), (473, 628), (895, 590)]
JEFE = [(657, 161), (692, 157)]
# El menú la aleja: ocupa esta parte del fondo, pegada abajo a la derecha.
LEJOS = 0.85
ANCHO, ALTO = 1920, 1080
ZOOM = ANCHO * LEJOS / 1536


def lugar_en_fondo(x, y):
    return ANCHO - (1536 - x) * ZOOM, ALTO - (864 - y) * ZOOM


def fondo():
    """La escena sin brasas, más lejos: sigue la arena a la izquierda y el cielo arriba."""
    import numpy as np
    from scipy.ndimage import gaussian_filter

    A = np.asarray(Image.open(R / "arte/escena-original.jpg").convert("RGB")).astype(np.float32)
    # Quita las brasas dibujadas para que suban de verdad.
    for x, y in CHISPAS:
        t = 38 if y > 700 else 21
        y0, y1, x0, x1 = max(0, y - t), y + t, max(0, x - t), min(1536, x + t)
        s = np.linspace(0, 1, x1 - x0)[None, :, None]
        relleno = A[y0:y1, x0:x0 + 1] * (1 - s) + A[y0:y1, x1 - 1:x1] * s
        A[y0:y1, x0:x1] = gaussian_filter(relleno, (4, 0, 0))
    izq, arriba = round(ANCHO / ZOOM) - 1536, round(ALTO / ZOOM) - 864
    A = np.pad(A, ((0, 0), (izq, 0), (0, 0)), mode="symmetric")
    # Arriba solo se refleja cielo; donde habría columnas, luna u orejas, las
    # primeras filas se van difuminando hacia arriba.
    cielo = np.ones((arriba, A.shape[1]), np.float32)
    for x0, y0, x1 in [(-izq, 12, 225), (540, 8, 830), (880, 16, 1360), (1390, 8, 1536)]:
        cielo[y0:, x0 + izq:x1 + izq] = 0
    suave = np.clip(gaussian_filter(cielo, 9) * 2 - 1, 0, 1)[..., None]
    fila = A[:8].mean(0)
    # De cada borrado se pasa al siguiente poco a poco, para que no haya rayas.
    niveles = [gaussian_filter(fila, (s, 0), mode="nearest") for s in (3, 14, 40, 90, 160)]
    k = np.linspace(0, len(niveles) - 1.001, arriba)
    bruma = np.stack([niveles[int(v)] * (1 - v % 1) + niveles[int(v) + 1] * (v % 1) for v in k])
    tapa = (A[:arriba] * suave + bruma * (1 - suave))[::-1]
    A = np.concatenate([tapa, A])
    f = np.asarray(Image.fromarray(np.clip(A, 0, 255).astype(np.uint8)).resize((ANCHO, ALTO), Image.LANCZOS)).astype(np.float32)
    f += (f - gaussian_filter(f, (1.2, 1.2, 0))) * 0.5
    # La orilla izquierda se pierde en la oscuridad: ahí van el logo y el jugador.
    x = np.linspace(0, 1, ANCHO)[None, :, None]
    y = np.linspace(0, 1, ALTO)[:, None, None]
    def sube(v, de, a_):
        v = np.clip((v - de) / (a_ - de), 0, 1)
        return v * v * (3 - 2 * v)

    f *= (0.10 + 0.90 * sube(x, 0.04, 0.42)) * (0.45 + 0.55 * sube(y, 0, 0.24))
    return Image.fromarray(np.clip(f, 0, 255).astype(np.uint8))


# Dos fondos animados: el completo ocupa unos 130 MB de memoria; el chico, 35, y es para ventanas chicas.
CUADROS, MS = 16, 170
HD = 1400


def zonas(donde=lugar_en_fondo, w=ANCHO, h=ALTO):
    """Lo que se mueve, de 0 a 1."""
    import numpy as np
    from scipy.ndimage import gaussian_filter

    def zona(puntos, suave):
        i = Image.new("L", (w, h))
        ImageDraw.Draw(i).polygon([donde(x, y) for x, y in puntos], fill=255)
        return gaussian_filter(np.asarray(i, np.float32) / 255, suave)

    # La espada va con la cabeza: así su borde no se dobla.
    cabeza = zona([(872, 48), (1200, 0), (1360, 16), (1520, 120), (1520, 264), (1296, 336), (1200, 320), (1000, 344), (928, 264)], 26)
    torso = zona([(752, 296), (1000, 320), (1296, 304), (1440, 376), (1440, 560), (1296, 576), (960, 576), (840, 560), (752, 480)], 31)
    cola = zona([(1352, 576), (1520, 576), (1520, 720), (1352, 720)], 19)
    rojo = zona([(974, 190), (1042, 176), (1046, 227), (978, 241)], 2)
    azul = zona([(1105, 160), (1179, 144), (1183, 190), (1110, 206)], 2)
    return cabeza, torso, cola, rojo, azul


def viva(F):
    """La rata respira, mece la cabeza y mueve la cola; brillan lentes, brasas y fuego. Todo da la vuelta justo."""
    import numpy as np
    from scipy.ndimage import map_coordinates

    B = np.asarray(F).astype(np.float32)
    cabeza, torso, cola, rojo, azul = zonas()
    h, w = B.shape[:2]
    Y, X = np.mgrid[0:h, 0:w].astype(np.float32)
    luces = []
    cuello = lugar_en_fondo(1136, 336)
    for x, y in (lugar_en_fondo(*p) for p in FUEGOS):
        luces.append(np.exp(-(((X - x) / 55) ** 2 + ((Y - y) / 55) ** 2)))
    lente, ojos = lugar_en_fondo(904, 192), [[round(v) for v in lugar_en_fondo(*p)] for p in JEFE]
    cuadros = []
    for n in range(CUADROS):
        f = n / CUADROS
        a = 2 * np.pi * f
        aire = np.sin(a)
        giro = np.radians(1.1) * np.sin(a - 0.9)
        dx = cabeza * (-(Y - cuello[1]) * giro) + cola * 8 * np.sin(a + Y / 95)
        dy = cabeza * ((X - cuello[0]) * giro - 5 * aire) - torso * 5 * aire * (1 - cabeza)
        C = np.stack([map_coordinates(B[..., c], [Y - dy, X - dx], order=1, mode="nearest") for c in range(3)], -1)

        def sigue(z):
            return map_coordinates(z, [Y - dy, X - dx], order=1)[..., None]

        # Un brillo cruza los dos lentes una vez por vuelta.
        raya = np.exp(-(((X + 0.45 * (Y - lente[1])) - (lente[0] + 760 * f)) / 16) ** 2)[..., None]
        lentes = sigue(rojo) + sigue(azul)
        C += lentes * (raya * 150 + C * 0.13 * np.sin(2 * a)[None])
        for k, luz in enumerate(luces):
            C += C * luz[..., None] * (0.28 * np.sin(a * (3 + k) + k) + 0.12 * np.sin(a * 7 + 2 * k))
        # El jefe del fondo parpadea.
        if n == 10:
            for x, y in ojos:
                tapa = np.clip(1.6 - np.hypot(X - x, Y - y) / 16, 0, 1)[..., None]
                C = C * (1 - tapa) + C[y + 29, x] * tapa
        for k, (x, y) in enumerate(lugar_en_fondo(*p) for p in CHISPAS):
            g = (f + k * 0.37) % 1
            px, py = x + 12 * np.sin(2 * np.pi * (g + k * 0.2)), y + 45 - 90 * g
            brillo = np.sin(np.pi * g) ** 0.7
            lado = 7 if k % 3 else 9
            halo = np.exp(-(((X - px) / 20) ** 2 + ((Y - py) / 20) ** 2))[..., None]
            C += halo * brillo * np.array([95, 28, 10])
            nucleo = (np.clip(lado + .5 - abs(X - px), 0, 1) * np.clip(lado + .5 - abs(Y - py), 0, 1))[..., None] * brillo
            C = C * (1 - nucleo) + nucleo * np.array([255, 150, 88])
        i = Image.fromarray(np.clip(C, 0, 255).astype(np.uint8))
        # Solo tonos pares: no se nota y pesa bastante menos.
        cuadros.append((Image.fromarray(np.asarray(i) & 0xFE), MS))
    return cuadros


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
MUNDO = """
...wwwww...
..w..w..w..
.w..w.w..w.
w...w.w...w
wwwwwwwwwww
w...w.w...w
wwwwwwwwwww
w...w.w...w
.w..w.w..w.
..w..w..w..
...wwwww..."""
PERSONA = """
....www....
....www....
....www....
...........
wwwwwwwwwww
...wwwww...
....www....
....www....
...ww.ww...
...w...w...
..ww...ww.."""
TINTAS = {"w": (244, 246, 252), "a": (240, 244, 250), "b": (170, 186, 206), "c": (214, 158, 52), "d": (150, 98, 52)}


def boton(ancho, cara, borde, luz, labio, orillas=None, alto=20):
    """Dos cuadritos por punto de Minecraft, con las esquinas cortadas."""
    w, h = ancho * 2, alto * 2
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


def extension(i):
    return ".apng" if isinstance(i, list) else ".png"


def cuadro(nombre, i):
    return Image.open(UI / f"img/{nombre}.png").convert("RGBA").crop((40 * i, 0, 40 * i + 40, 22))


def apng(cuadros, salida):
    """Guarda (imagen, ms) con cuadros completos: el juego no mezcla cuadros parciales."""
    w, h = cuadros[0][0].size
    sec, partes = 0, []

    def trozo(tipo, d):
        partes.append(struct.pack(">I", len(d)) + tipo + d + struct.pack(">I", zlib.crc32(tipo + d)))

    for i, (im, ms) in enumerate(cuadros):
        # Pillow comprime cada cuadro y de ahí se toman la cabecera y los datos.
        s = io.BytesIO()
        im.save(s, "PNG", optimize=True)
        crudo, k, d = s.getvalue(), 8, b""
        while k < len(crudo):
            n, tipo = struct.unpack(">I4s", crudo[k:k + 8])
            if tipo == b"IHDR" and i == 0:
                trozo(b"IHDR", crudo[k + 8:k + 8 + n])
                trozo(b"acTL", struct.pack(">II", len(cuadros), 0))
            elif tipo == b"IDAT":
                d += crudo[k + 8:k + 8 + n]
            k += n + 12
        trozo(b"fcTL", struct.pack(">IIIIIHHBB", sec, w, h, 0, 0, ms, 1000, 0, 0))
        sec += 1
        if i == 0:
            trozo(b"IDAT", d)
        else:
            trozo(b"fdAT", struct.pack(">I", sec) + d)
            sec += 1
    trozo(b"IEND", b"")
    salida.write_bytes(b"\x89PNG\r\n\x1a\n" + b"".join(partes))


def historia(fondo_, queso):
    """Corre por el queso, se lo come, festeja, duerme la siesta y regresa por otro."""
    ini, fin, paso = 12, 342, 10
    v = []

    def pon(rata, x, ms, con_queso):
        i = fondo_.copy()
        if con_queso:
            i.alpha_composite(queso, (fin + 24, 19))
        i.alpha_composite(rata, (x, 10))
        v.append((i, ms))

    for k, x in enumerate(range(ini, fin, paso)):
        pon(cuadro("ratita-corre", k % 4), x, 70, True)
    for k, ms in ((0, 260), (1, 260), (2, 260), (3, 260), (4, 260), (5, 260), (6, 200), (7, 200), (6, 200), (7, 200)):
        pon(cuadro("ratita-come", k), fin, ms, False)
    for k in range(6):
        pon(cuadro("ratita-duerme", k % 2), fin, 550, False)
    for k, x in enumerate(range(fin, ini, -paso)):
        pon(ImageOps.mirror(cuadro("ratita-corre", k % 4)), x, 70, x < 150)
    return v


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
    # El que guarda los de Essential: flecha arriba para abrir, abajo para cerrar.
    for n, sube in (("abre", True), ("cierra", False)):
        for fin, estilo in (("", gris), ("-encima", claro)):
            i = boton(80, **estilo, alto=16)
            d = ImageDraw.Draw(i)
            for k in range(4):
                y = 10 + 2 * (k if sube else 3 - k)
                d.rectangle([139 - 2 * k, y, 142 + 2 * k, y + 1], fill=CIAN if sube else ROJO)
            b[n + fin] = i
    queso = Image.open(UI / "img/queso.png").convert("RGBA")
    # Al pasar el mouse ya llegó y come sin parar.
    b["multi"] = historia(b["multi"], queso)
    base = b["multi-encima"]
    b["multi-encima"] = []
    for k in (0, 1, 2, 3, 4, 5, 6, 7, 6, 7):
        i = base.copy()
        i.alpha_composite(cuadro("ratita-come", k), (342, 10))
        b["multi-encima"].append((i, 170))

    def icono(dibujo):
        i = Image.new("RGBA", (11, 11), (0, 0, 0, 0))
        for y, fila in enumerate(dibujo.split()):
            for x, c in enumerate(fila):
                if c in TINTAS:
                    i.putpixel((x, y), (*TINTAS[c], 255))
        return i.resize((22, 22), Image.NEAREST)

    for n in ("largo", "largo-encima"):
        b[n].alpha_composite(icono(ESPADA), (14, 7))
    for n, dibujo in (("idioma", MUNDO), ("accesibilidad", PERSONA)):
        for fin, estilo in (("", gris), ("-encima", claro)):
            b[n + fin] = i = boton(20, **estilo)
            # Sombra de un punto, como las letras.
            i.alpha_composite(Image.composite(Image.new("RGBA", (22, 22), (14, 15, 24, 255)), Image.new("RGBA", (22, 22)), icono(dibujo).getchannel("A")), (11, 10))
            i.alpha_composite(icono(dibujo), (9, 8))
    return b


BOTONES = {
    "mc_titlescreen_multiplayer_button": "multi",
    "mc_titlescreen_singleplayer_button": "largo",
    "forge_titlescreen_mods_button": "corto",
    "mc_titlescreen_realms_button": "corto",
    "mc_titlescreen_options_button": "corto",
    "mc_titlescreen_quit_button": "corto",
    "mc_titlescreen_language_button": "idioma",
    "mc_titlescreen_accessibility_button": "accesibilidad",
}
# Accesos de Obscure API y Supplementaries: solo configuración, y siguen en Mods.
SOBRAN = ["376346", "604346"]


# Host, Social, Wardrobe, Pictures, Settings, Account y sus avisos.
ESSENTIAL = ["42", "84", "105", "147", "168", "189", "2211", "2412", "2613"]
CUENTA = "189"


def maqueta(F, L, frase, B, encima, abierto, momento=0):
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
        imagen = B[n][momento % len(B[n])][0] if isinstance(B[n], list) else B[n]
        M.alpha_composite(imagen.resize((bw * e, 20 * e), Image.NEAREST), (bx * e, by * e))
        fb = ImageFont.truetype(str(UI / "fuentes/Rubik-Bold.ttf"), 36)
        d.text(((bx + bw / 2) * e + 4, (by + 9.5) * e + 4), t, font=fb, fill=(20, 20, 26), anchor="mm")
        d.text(((bx + bw / 2) * e, (by + 9.5) * e), t, font=fb, fill="white", anchor="mm")
    for i, t in enumerate(["Host", "Social", "Wardrobe", "Pictures", "Settings", "Account"] if abierto else []):
        by = 97 + 24 * i
        capa = Image.new("RGBA", M.size, (0, 0, 0, 0))
        ImageDraw.Draw(capa).rectangle([392 * e, by * e, 472 * e, (by + 20) * e], fill=(40, 40, 44, 235), outline=(0, 0, 0, 255), width=4)
        M.alpha_composite(capa)
        ImageDraw.Draw(M).text((398 * e, (by + 10) * e), t, font=f, fill="white", anchor="lm")
    n = "cierra" if abierto else "abre"
    M.alpha_composite(B[n].resize((80 * e, 16 * e), Image.NEAREST), (392 * e, 240 * e))
    fb = ImageFont.truetype(str(UI / "fuentes/Rubik-Bold.ttf"), 34)
    d.text((429 * e + 4, 247.5 * e + 4), "Essential", font=fb, fill=(20, 20, 26), anchor="mm")
    d.text((429 * e, 247.5 * e), "Essential", font=fb, fill="white", anchor="mm")
    return M.convert("RGB")


LOGO = (12, 20, 264, 51)
FRASE = (112, 80, 100, 23)
GIRO = -4
CADA = 8



# Tamaño del menú según la ventana: (escala, más ancha que, más alta que).
# Solo vale en el menú principal; al salir vuelve la escala de cada quien.
ESCALAS = [(2, 1200, 640), (3, 2300, 1250), (4, 3000, 1700)]


EN = "/config/fancymenu/assets/"


def aparte(nombre, orden, condiciones, cuerpo):
    """Un diseño con una sola cosa que se suma al del menú si la ventana cumple."""
    filas = "".join(f"  [loading_requirement:fancymenu_loading_requirement_is_window_{que}_bigger_than][requirement_mode:{modo}][req_id:zaza-{nombre}-{que}] = {valor}\n"
                    for que, modo, valor in condiciones)
    ids = "".join(f"zaza-{nombre}-{que};" for que, _, _ in condiciones)
    return f"""type = fancymenu_layout

layout-meta {{
  identifier = title_screen
  render_custom_elements_behind_vanilla = false
  last_edited_time = 1792524497640
  is_enabled = true
  randommode = false
  randomgroup = 1
  randomonlyfirsttime = false
  layout_index = {orden}
  [loading_requirement_container_meta:zaza-{nombre}] = [groups:][instances:{ids}]
{filas}}}

{cuerpo}"""


def escala(n, ancho, alto):
    return aparte(f"escala-{n}", n, [("width", "if", ancho), ("height", "if", alto)],
                  f"customization {{\n  action = setscale\n  scale = {n}\n}}\n")


def fondo_segun(nombre, modo):
    """La PC solo carga el fondo que le toca. El fijo se ve mientras tanto."""
    return aparte(nombre, 1, [("width", modo, HD)], f"""menu_background {{
  instance_identifier = zaza-{nombre}
  background_type = image
  show_background = true
  image_path = [source:local]{EN}zaza-{nombre}.apng
  fallback_path = [source:local]{EN}zaza-fondo.jpg
  slide = false
  repeat_texture = false
  parallax = false
  restart_animated_on_menu_load = false
}}
""")


def diseno(zip_):
    t = zipfile.ZipFile(zip_).read("overrides/config/fancymenu/customization/tewst44.txt").decode()
    en = EN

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
    t = cambia(t, "[source:local]test2.jpg", show_background="false", image_path=f"[source:local]{en}zaza-fondo.jpg")
    # Se recorta en vez de estirarse cuando la ventana no es 16:9.
    t = cambia(t, "action = backgroundoptions", keepaspectratio="true")
    t = cambia(t, "[source:local]bossespng.png", source=f"[source:local]{en}zaza-logo.png", **lugar(LOGO))
    frases = '{"placeholder":"randomtext","values":{"source":"%szaza-frases.txt","interval":"%d"}}' % (en, CADA)
    t = cambia(t, "source = Defeat them all.", source=frases, rotation=f"{GIRO}.0", scale="1.2", **lugar(FRASE))
    for quien, b in BOTONES.items():
        linea = f"  instance_identifier = {quien}\n"
        assert t.count(linea) == 1, quien
        x = ".apng" if b == "multi" else ".png"
        t = t.replace(linea, linea + f"  backgroundnormal = [source:local]{en}zaza-{b}{x}\n  backgroundhovered = [source:local]{en}zaza-{b}-encima{x}\n")

    def bloque(quien):
        i = t.index(f"  instance_identifier = {quien}\n")
        a = t.rindex("vanilla_button {\n", 0, i)
        return a, t.index("\n}\n", i) + 3

    def condiciona(b, quien, modo):
        """El elemento solo se ve si zaza_essential vale 1, o si no."""
        c = re.search(r"element_loading_requirement_container_identifier = (\S+)", b)[1]
        vacio = f"  [loading_requirement_container_meta:{c}] = [groups:][instances:]\n"
        assert b.count(vacio) == 1, quien
        return b.replace(vacio, vacio.replace("instances:", f"instances:zaza-{quien};") +
            f"  [loading_requirement:fancymenu_visibility_requirement_is_variable_value][requirement_mode:{modo}][req_id:zaza-{quien}] = zaza_essential:1\n")

    for quien in SOBRAN:
        a, z = bloque(quien)
        assert t[a:z].count("  is_hidden = false\n") == 1, quien
        t = t[:a] + t[a:z].replace("  is_hidden = false\n", "  is_hidden = true\n") + t[z:]
    a, z = bloque(CUENTA)
    molde = t[a:z]
    for quien in ESSENTIAL:
        a, z = bloque(quien)
        t = t[:a] + condiciona(t[a:z], quien, "if") + t[z:]
    nuevos = ""
    for n, valor, modo in (("abre", 1, "if_not"), ("cierra", 0, "if")):
        # Mismas propiedades que un botón normal, con ids propios.
        b = molde.replace("vanilla_button {", "element {").replace("  is_hidden = false\n", "")
        for k, viejo in enumerate(sorted(set(re.findall(r"[0-9a-f]{8}-[0-9a-f-]{27}-\d+", b)))):
            b = b.replace(viejo, f"zaza-{n}-{k}")
        b, veces = re.subn(r"(\[type:generic\] = )\[executables:\]\n", lambda x: f"{x[1]}[executables:zaza-{n}-toca;]\n"
            f"  [executable_action_instance:zaza-{n}-toca][action_type:set_variable] = zaza_essential:{valor}\n", b)
        assert veces == 1
        for k, v in dict(element_type="custom_button", instance_identifier=f"zaza-{n}-essential", anchor_point="element",
                         x=0, y=23, width=80, height=16).items():
            b, veces = re.subn(rf"(?m)^  {k} = .*$", f"  {k} = {v}", b)
            assert veces == 1, k
        b = b.replace("  anchor_point = element\n", f"""  anchor_point = element
  anchor_point_element = {CUENTA}
  label = Essential
  backgroundnormal = [source:local]{en}zaza-{n}.png
  backgroundhovered = [source:local]{en}zaza-{n}-encima.png
""")
        nuevos += condiciona(b, n, modo) + "\n"
    i = t.index("vanilla_button {\n")
    return t[:i] + nuevos + t[i:]


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--modpack")
    p.add_argument("--maqueta")
    p.add_argument("--frase", default=(SAL / "frases.txt").read_text(encoding="utf-8").splitlines()[0])
    p.add_argument("--encima", type=int, nargs="*", default=[])
    p.add_argument("--abierto", action="store_true")
    p.add_argument("--fondo", action="store_true", help="rehace el fondo animado (tarda un minuto; pide numpy y scipy)")
    a = p.parse_args()
    L = logo()
    if a.fondo:
        F = fondo()
        F.save(SAL / "fondo.jpg", quality=93, subsampling=0)
        cuadros = viva(F)
        apng(cuadros, SAL / "fondo-hd.apng")
        apng([(i.resize((960, 540), Image.LANCZOS), ms) for i, ms in cuadros], SAL / "fondo.apng")
    F = Image.open(SAL / "fondo.jpg")
    L.save(SAL / "logo.png", optimize=True)
    B = botones()
    for n, i in B.items():
        if isinstance(i, list):
            apng(i, SAL / f"{n}.apng")
        else:
            i.save(SAL / f"{n}.png", optimize=True)
    van = {f: f"config/fancymenu/assets/zaza-{f}" for f in ["fondo.jpg", "fondo.apng", "fondo-hd.apng", "logo.png", "frases.txt", *(f"{n}{extension(i)}" for n, i in B.items())]}
    van["menu.txt"] = "config/fancymenu/customization/tewst44.txt"
    for n, ancho, alto in ESCALAS:
        van[f"escala-{n}.txt"] = f"config/fancymenu/customization/zaza-escala-{n}.txt"
        (SAL / f"escala-{n}.txt").write_text(escala(n, ancho, alto), encoding="utf-8", newline="\n")
    for n, modo in (("fondo", "if_not"), ("fondo-hd", "if")):
        van[f"{n}.txt"] = f"config/fancymenu/customization/zaza-{n}.txt"
        (SAL / f"{n}.txt").write_text(fondo_segun(n, modo), encoding="utf-8", newline="\n")
    (SAL / "archivos.json").write_text(json.dumps(van, indent=2) + "\n")
    if a.modpack:
        (SAL / "menu.txt").write_text(diseno(a.modpack), encoding="utf-8", newline="\n")
    if a.maqueta:
        maqueta(F, L, a.frase, B, a.encima, a.abierto).save(a.maqueta)
