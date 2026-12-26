"""Dibuja las tiras de la ratita del progreso. Uso: python arte/ratita.py (pide Pillow)."""
from math import sin, pi
from PIL import Image

AN, AL = 40, 22
K, G, L, P, W, R, C, B = [tuple(bytes.fromhex(h)) + (255,) for h in
    ("1B1922", "565163", "7C7689", "F59DB4", "FFFFFF", "E5262D", "22A9DB", "B51F28")]
Q1, Q2, Q3 = [tuple(bytes.fromhex(h)) + (255,) for h in ("FFCB3D", "E79A1C", "FFE78C")]


class Hoja:
    def __init__(s, an=AN, al=AL):
        s.i = Image.new("RGBA", (an, al)); s.p = s.i.load()

    def r(s, x, y, an, al, c):
        for j in range(y, y + al):
            for i in range(x, x + an):
                if 0 <= i < s.i.width and 0 <= j < s.i.height:
                    s.p[i, j] = c

    def borde(s):
        """Contorno claro para que se lea sobre el fondo oscuro."""
        o = s.i.copy().load()
        for y in range(s.i.height):
            for x in range(s.i.width):
                if o[x, y][3] == 0 and any(
                    0 <= x + a < s.i.width and 0 <= y + b < s.i.height and o[x + a, y + b][3]
                    for a, b in ((1, 0), (-1, 0), (0, 1), (0, -1))):
                    s.p[x, y] = K
        return s.i


def cola(h, y, fase):
    for i in range(9):
        h.r(9 - i, round(y + sin(fase + i * .75) * 1.6) - i // 4, 1, 2 if i < 4 else 1, P)


def cabeza(h, x, y, boca=0):
    h.r(x + 1, y - 4, 5, 5, G); h.r(x + 2, y - 3, 3, 3, P)          # oreja
    h.r(x, y, 11, 8, G); h.r(x + 11, y + 3, 2, 4, G)                 # cara y hocico
    h.r(x + 3, y + 6, 9, 2, L)
    h.r(x + 12, y + 3, 2, 2, P)                                      # nariz
    h.r(x + 1, y + 1, 11, 4, W); h.r(x + 3, y + 2, 3, 2, R); h.r(x + 8, y + 2, 3, 2, C)
    if boca:
        h.r(x + 9, y + 7, 3, 2, K); h.r(x + 9, y + 9, 3, 1, L)
    else:
        h.r(x + 10, y + 7, 1, 2, W)                                  # dientes


H1, H2 = (214, 216, 226, 235), (170, 172, 190, 170)                  # humo


def porro(h, x, y, n):
    h.r(x, y, 5, 1, W); h.r(x, y + 1, 4, 1, L); h.r(x + 5, y, 1, 1, Q1 if n % 2 else R)
    for k in range(4):                                               # sube y se queda atrás
        t = k + n / 4
        g = 2 if t > 1 else 1
        h.r(round(x + 5 - t * 1.6 + sin(t * 2.4)), round(y - 2 - t * 3.2), g, g, H1 if t < 2.2 else H2)


def corre():
    # Patas: (trasera, trasera, delantera, delantera) en cada cuadro.
    for n, patas in enumerate(((7, 12, 20, 23), (9, 13, 17, 21), (12, 10, 18, 19), (8, 14, 16, 22))):
        h = Hoja(); y = (1, 0, 1, 2)[n]
        cola(h, 11 + y, n * pi / 2)
        for i, x in enumerate(patas):
            h.r(x, 15 + y, 2, 4 - y - (1 if (i + n) % 2 else 0), L if i % 2 else G)
            h.r(x, 18 - (1 if (i + n) % 2 else 0), 3, 1, P)
        h.r(9, 7 + y, 13, 8, G); h.r(8, 9 + y, 2, 5, G); h.r(11, 13 + y, 10, 2, L)
        cabeza(h, 18, 5 + y)
        h.r(17, 11 + y, 4, 2, B); h.r(16, 12 + y, 2, 2, R)           # paliacate
        e = h.borde(); o = Hoja(); o.i.alpha_composite(e)
        porro(o, 31, 12 + y, n)
        yield o.i


def sentada(boca, y=0, brazos=0):
    h = Hoja()
    cola(h, 16 + y, 1); h.r(10, 9 + y, 11, 10, G); h.r(14, 12 + y, 6, 6, L)
    h.r(11, 19 + y, 4, 1, P); h.r(17, 19 + y, 4, 1, P)
    cabeza(h, 13, 5 + y, boca); h.r(12, 12 + y, 9, 2, B)
    if brazos:                                                       # ¡ganó!
        h.r(8, 7 + y, 2, 5, G); h.r(8, 5 + y, 2, 2, P); h.r(27, 8 + y, 2, 5, G); h.r(27, 6 + y, 2, 2, P); h.r(21, 12 + y, 7, 2, G)
    else:
        h.r(19, 14 + y, 5, 2, G); h.r(24, 14 + y, 2, 2, P)
    return h


def queso(h, x, y, mordidas):
    q = Hoja(11, 9)
    for i in range(11):
        q.r(i, max(0, 5 - i // 2 - 1), 1, 9, Q1)
    q.r(0, 7, 11, 2, Q2); q.r(6, 1, 5, 1, Q3); q.r(3, 5, 2, 1, Q2); q.r(7, 3, 2, 2, Q2)
    corte = (0, 4, 8)[mordidas]
    for i in range(corte + 1 if corte else 0):
        for j in range(9):
            if i < corte or j % 3 == 1:
                q.p[i, j] = (0, 0, 0, 0)
    h.i.alpha_composite(q.i, (x, y))


def come():
    for n in range(6):                                               # tres mordidas
        h = sentada(n % 2 == 0)
        if n < 6 and n // 2 < 3:
            queso(h, 23 - (0, 4, 8)[n // 2], 10, n // 2)
        if n % 2:
            h.r(26, 17, 1, 1, Q1); h.r(23, 19, 1, 1, Q2)
        yield h.borde()
    for y in (0, 1):                                                 # feliz
        yield sentada(0, y, 1).borde()


def cae():
    for n in range(2):                                               # panza arriba
        h = Hoja(); cola(h, 17, 0)
        h.r(9, 12, 13, 7, G); h.r(10, 12, 11, 3, L)
        for x in (10, 13, 17, 20):
            h.r(x, 8 + (n + x) % 2, 2, 4, G); h.r(x, 7 + (n + x) % 2, 2, 1, P)
        h.r(20, 11, 10, 8, G); h.r(30, 13, 2, 3, G); h.r(31, 13, 2, 2, P); h.r(20, 17, 4, 3, G); h.r(21, 18, 2, 2, P)
        for a, b in ((0, 0), (2, 0), (1, 1), (0, 2), (2, 2)):
            h.r(23 + a, 12 + b, 1, 1, W); h.r(27 + a, 12 + b, 1, 1, W)
        h.r(18, 13, 3, 5, B)
        e = h.borde(); o = Hoja(); o.i.alpha_composite(e)
        for a in ((22, 5), (27, 3), (31, 6)) if n else ((21, 3), (26, 6), (30, 3)):   # estrellitas
            o.r(a[0], a[1] + 1, 3, 1, Q3); o.r(a[0] + 1, a[1], 1, 3, Q3)
        yield o.i


def duerme():
    for n in range(2):
        h = Hoja(); y = n
        h.r(8, 11 + y, 16, 8 - y, G); h.r(10, 10 + y, 11, 2, G); h.r(10, 17, 13, 2, L)
        h.r(19, 10, 5, 4, G); h.r(20, 11, 3, 2, P)
        h.r(18, 13, 11, 6, G); h.r(29, 15, 2, 3, G); h.r(30, 15, 2, 2, P)
        h.r(20, 15, 3, 1, K); h.r(25, 15, 3, 1, K); h.r(7, 18, 14, 1, P); h.r(6, 17, 2, 1, P)
        e = h.borde(); o = Hoja(); o.i.alpha_composite(e)
        for x, z, t in ((26, 5, 3), (30, 0, 4)) if n else ((25, 6, 3), (29, 2, 3)):
            o.r(x, z, t, 1, W); o.r(x, z + t - 1, t, 1, W)
            for k in range(t):
                o.r(x + t - 1 - k, z + k, 1, 1, W)
        yield o.i


def tira(nombre, cuadros):
    cuadros = list(cuadros)
    t = Image.new("RGBA", (AN * len(cuadros), AL))
    for n, c in enumerate(cuadros):
        t.paste(c, (AN * n, 0))
    t.save(f"crates/launcher/ui/img/{nombre}.png", optimize=True)


if __name__ == "__main__":
    tira("ratita-corre", corre()); tira("ratita-come", come())
    tira("ratita-cae", cae()); tira("ratita-duerme", duerme())
    q = Hoja(13, 11); queso(q, 1, 1, 0); q.borde().save("crates/launcher/ui/img/queso.png", optimize=True)
