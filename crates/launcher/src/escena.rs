//! La escena de Inicio, viva: la rata respira, voltea a ver el mouse y mueve la cola.
//!
//! Se calcula cuadro por cuadro con el procesador, solo cuando se está viendo,
//! y baja sola los cuadros por segundo si la PC es lenta.
//! Las medidas están en puntos de una escena de 1920x1080.

use crate::{Estado, Ventana};
use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

type Lienzo = SharedPixelBuffer<Rgb8Pixel>;

/// Ancho de la barra lateral, donde empieza la escena.
const BARRA: f32 = 76.0;
const LENTES: [[(f32, f32); 4]; 2] = [
    [(1218., 238.), (1303., 220.), (1307., 284.), (1222., 301.)],
    [(1381., 200.), (1474., 180.), (1479., 238.), (1387., 258.)],
];
const FUEGOS: [(f32, f32); 3] = [(202., 645.), (592., 785.), (1120., 738.)];
const OJOS: [(f32, f32); 2] = [(821., 202.), (865., 197.)];
const CHISPAS: usize = 26;

/// El movimiento se calcula en las esquinas de cuadros de este lado y se reparte adentro.
const LADO: usize = 8;

/// Cuánto jalan a una esquina la cabeza, el torso y la cola, de 0 a 1.
#[derive(Clone, Copy)]
struct Esquina {
    cabeza: f32,
    torso: f32,
    cola: f32,
}

struct Escena {
    original: Lienzo,
    zonas: Lienzo,
    /// Escena ya al tamaño de la ventana.
    base: Lienzo,
    /// La misma, con cada punto en un solo número para mezclar rápido.
    juntos: Vec<u32>,
    esquinas: Vec<Esquina>,
    /// Bloques que se mueven y si tocan los lentes.
    bloques: Vec<(u32, u32, bool)>,
    lentes: Vec<bool>,
}

/// Lee un punto intermedio mezclando sus cuatro vecinos.
fn toma(p: &[Rgb8Pixel], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    let (x, y) = (x.clamp(0.0, w as f32 - 1.001), y.clamp(0.0, h as f32 - 1.001));
    let (i, j) = (x as usize, y as usize);
    let (u, v) = (x - i as f32, y - j as f32);
    let k = j * w + i;
    let (a, b, c, d) = (p[k], p[k + 1], p[k + w], p[k + w + 1]);
    let m = |a: u8, b: u8, c: u8, d: u8| {
        let arriba = a as f32 + (b as f32 - a as f32) * u;
        let abajo = c as f32 + (d as f32 - c as f32) * u;
        arriba + (abajo - arriba) * v
    };
    [m(a.r, b.r, c.r, d.r), m(a.g, b.g, c.g, d.g), m(a.b, b.b, c.b, d.b)]
}

/// Lo mismo con enteros y los tres colores a la vez; `u` y `v` van de 0 a 255.
#[inline(always)]
fn vecinos(p: &[u32], w: usize, o: usize, u: u32, v: u32) -> u32 {
    let m = |a: u32, b: u32, t: u32| {
        let rb = ((a & 0xFF00FF) * (256 - t) + (b & 0xFF00FF) * t) >> 8 & 0xFF00FF;
        let g = ((a & 0xFF00) * (256 - t) + (b & 0xFF00) * t) >> 8 & 0xFF00;
        rb | g
    };
    m(m(p[o], p[o + 1], u), m(p[o + w], p[o + w + 1], u), v)
}

fn estira(o: &Lienzo, w: u32, h: u32) -> Lienzo {
    let mut s = Lienzo::new(w, h);
    let (ow, oh) = (o.width() as usize, o.height() as usize);
    let (ex, ey) = (ow as f32 / w as f32, oh as f32 / h as f32);
    for (k, p) in s.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((k as u32 % w) as f32 + 0.5, (k as u32 / w) as f32 + 0.5);
        *p = pixel(toma(o.as_slice(), ow, oh, x * ex - 0.5, y * ey - 0.5));
    }
    s
}

fn pixel(c: [f32; 3]) -> Rgb8Pixel {
    Rgb8Pixel::new((c[0] + 0.5) as u8, (c[1] + 0.5) as u8, (c[2] + 0.5) as u8)
}

fn dentro(q: &[(f32, f32); 4], x: f32, y: f32) -> bool {
    (0..4).all(|i| {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0) >= 0.0
    })
}

/// Un número fijo entre 0 y 1 para cada chispa.
fn azar(k: usize, n: u32) -> f32 {
    let mut a = (k as u32 + 1).wrapping_mul(0x9E37_79B9) ^ n.wrapping_mul(0x85EB_CA6B);
    a = (a ^ (a >> 15)).wrapping_mul(0x2C1B_3C6D);
    a = (a ^ (a >> 12)).wrapping_mul(0x297A_2D39);
    ((a ^ (a >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Recorre los puntos a menos de `r` de un centro.
fn alrededor(c: &mut Lienzo, e: f32, x: f32, y: f32, r: f32, mut f: impl FnMut(&mut Rgb8Pixel, f32, f32)) {
    let (w, h) = (c.width() as i32, c.height() as i32);
    let ini = |v: f32, m: i32| ((v * e) as i32).clamp(0, m);
    let (x0, x1, y0, y1) = (ini(x - r, w), ini(x + r, w), ini(y - r, h), ini(y + r, h));
    let p = c.make_mut_slice();
    for j in y0..y1 {
        for i in x0..x1 {
            f(&mut p[(j * w + i) as usize], (i as f32 + 0.5) / e - x, (j as f32 + 0.5) / e - y);
        }
    }
}

fn mezcla(p: &mut Rgb8Pixel, c: [f32; 3], a: f32) {
    let m = |v: u8, c: f32| (v as f32 + (c - v as f32) * a) as u8;
    *p = Rgb8Pixel::new(m(p.r, c[0]), m(p.g, c[1]), m(p.b, c[2]));
}

impl Escena {
    fn nueva(original: Lienzo) -> Option<Self> {
        let zonas = Image::load_from_data(include_bytes!("../ui/img/movimiento.png"), Some("png")).ok()?.to_rgb8()?;
        Some(Self { original, zonas, base: Lienzo::new(0, 0), juntos: vec![], esquinas: vec![], bloques: vec![], lentes: vec![] })
    }

    fn ajusta(&mut self, w: u32) {
        let h = (w * 9 / 16).max(1);
        if (self.base.width(), self.base.height()) == (w, h) {
            return;
        }
        self.base = estira(&self.original, w, h);
        self.juntos = self.base.as_slice().iter().map(|p| (p.r as u32) << 16 | (p.g as u32) << 8 | p.b as u32).collect();
        let e = w as f32 / 1920.0;
        self.lentes = (0..w * h)
            .map(|i| LENTES.iter().any(|q| dentro(q, ((i % w) as f32 + 0.5) / e, ((i / w) as f32 + 0.5) / e)))
            .collect();
        let (w, h) = (w as usize, h as usize);
        let (zw, zh) = (self.zonas.width() as usize, self.zonas.height() as usize);
        let (bw, bh) = (w.div_ceil(LADO), h.div_ceil(LADO));
        self.esquinas.clear();
        for j in 0..=bh {
            for i in 0..=bw {
                let k = zw as f32 / w as f32 * LADO as f32;
                let z = toma(self.zonas.as_slice(), zw, zh, i as f32 * k - 0.5, j as f32 * k - 0.5);
                self.esquinas.push(Esquina { cabeza: z[0] / 255.0, torso: z[1] / 255.0, cola: z[2] / 255.0 });
            }
        }
        self.bloques.clear();
        for j in 0..bh {
            for i in 0..bw {
                let k = j * (bw + 1) + i;
                let quieto = [k, k + 1, k + bw + 1, k + bw + 2].iter().all(|k| {
                    let q = &self.esquinas[*k];
                    q.cabeza + q.torso + q.cola < 0.004
                });
                if !quieto {
                    let (x, y) = ((i * LADO) as f32 / e, (j * LADO) as f32 / e);
                    let lente = (1170.0..1530.0).contains(&x) && (130.0..350.0).contains(&y);
                    self.bloques.push((i as u32, j as u32, lente));
                }
            }
        }
    }

    /// `t` en segundos; `mira` es hacia dónde ve la rata, de -1 a 1.
    fn cuadro(&self, t: f32, mira: (f32, f32)) -> Lienzo {
        let mut c = self.base.clone();
        let (w, h) = (c.width() as usize, c.height() as usize);
        let e = w as f32 / 1920.0;
        let aire = (t * 1.75).sin();
        let giro = 0.016 * (t * 1.15 - 0.9).sin() + 0.014 * mira.0;
        let (vx, vy) = (13.0 * mira.0, 8.0 * mira.1 - 5.0 * aire);
        // El brillo cruza los lentes y descansa un rato.
        let brillo = 1130.0 + 900.0 * (t % 4.5) / 1.6;
        let pulso = 1.0 + 0.1 * (t * 2.6).sin();
        // Cuánto se corre cada esquina, en 65536avos de punto.
        let ew = w.div_ceil(LADO) + 1;
        let corre: Vec<(i32, i32)> = self
            .esquinas
            .iter()
            .enumerate()
            .map(|(k, q)| {
                let (x, y) = ((k % ew * LADO) as f32 / e, (k / ew * LADO) as f32 / e);
                let ola = if q.cola > 0.0 { 10.0 * (t * 2.1 + (y - 720.0) / 110.0).sin() } else { 0.0 };
                let dx = q.cabeza * (vx - (y - 420.0) * giro) + q.cola * ola;
                let dy = q.cabeza * ((x - 1420.0) * giro + vy) - q.torso * 5.0 * aire * (1.0 - q.cabeza);
                ((dx * e * 65536.0) as i32, (dy * e * 65536.0) as i32)
            })
            .collect();
        let s = c.make_mut_slice();
        let (tx, ty) = (((w - 1) << 16) as i32 - 1, ((h - 1) << 16) as i32 - 1);
        const L: i32 = LADO as i32;
        for &(bi, bj, lente) in &self.bloques {
            let k = bj as usize * ew + bi as usize;
            let (a, b, d, f) = (corre[k], corre[k + 1], corre[k + ew], corre[k + ew + 1]);
            let (x0, y0) = (bi as i32 * L, bj as i32 * L);
            for j in 0..L.min(h as i32 - y0) {
                let baja = |a: i32, d: i32| a + (d - a) / L * j;
                let (ix, iy) = (baja(a.0, d.0), baja(a.1, d.1));
                let (px, py) = ((baja(b.0, f.0) - ix) / L, (baja(b.1, f.1) - iy) / L);
                let (mut ox, mut oy) = ((x0 << 16) - ix, ((y0 + j) << 16) - iy);
                let fila = (y0 + j) as usize * w;
                let hasta = (x0 + L).min(w as i32);
                for (n, p) in s[fila + x0 as usize..fila + hasta as usize].iter_mut().enumerate() {
                    let (qx, qy) = (ox.clamp(0, tx), oy.clamp(0, ty));
                    let o = (qy >> 16) as usize * w + (qx >> 16) as usize;
                    let v = vecinos(&self.juntos, w, o, (qx >> 8) as u32 & 255, (qy >> 8) as u32 & 255);
                    *p = Rgb8Pixel::new((v >> 16) as u8, (v >> 8) as u8, v as u8);
                    if lente && self.lentes[o] {
                        let (x, y) = ((x0 as f32 + n as f32) / e, (y0 + j) as f32 / e);
                        let r = (x + 0.45 * (y - 240.0) - brillo) / 17.0;
                        let l = if r.abs() < 3.0 { 120.0 * (-r * r).exp() } else { 0.0 };
                        *p = pixel([p.r, p.g, p.b].map(|v| (v as f32 * pulso + l).min(254.0)));
                    }
                    ox += (1 << 16) - px;
                    oy -= py;
                }
            }
        }
        for (k, (x, y)) in FUEGOS.into_iter().enumerate() {
            let k = k as f32;
            let a = 0.22 * (t * (6.3 + k) + k).sin() + 0.13 * (t * 14.1 + 2.0 * k).sin();
            alrededor(&mut c, e, x, y, 120.0, |p, dx, dy| {
                let l = (1.0 - (dx * dx + dy * dy) / 14400.0).max(0.0);
                let l = 1.0 + a * l * l * l * l;
                *p = pixel([p.r, p.g, p.b].map(|v| (v as f32 * l).min(254.0)));
            });
        }
        // El jefe del fondo parpadea, a veces dos veces seguidas.
        let r = t % 6.7;
        if (5.0..5.16).contains(&r) || (t % 13.4 > 6.7 && (5.34..5.48).contains(&r)) {
            for (x, y) in OJOS {
                let k = self.base.as_slice()[((y + 34.0) * e) as usize * w + (x * e) as usize];
                let k = [k.r as f32, k.g as f32, k.b as f32];
                alrededor(&mut c, e, x, y, 26.0, |p, dx, dy| mezcla(p, k, (1.6 - dx.hypot(dy) / 16.0).clamp(0.0, 1.0)));
            }
        }
        for k in 0..CHISPAS {
            let vuelta = t / (6.0 + 7.0 * azar(k, 1)) + azar(k, 2);
            let g = vuelta.fract();
            // Cada vuelta sale de otro lugar.
            let n = 10 + vuelta as u32 % 50;
            let x = 1920.0 * azar(k, n) + 26.0 * (t * (0.6 + azar(k, 3)) + 6.0 * azar(k, 4)).sin();
            let y = 250.0 + 700.0 * azar(k, n + 60) - 300.0 * g;
            let a = (std::f32::consts::PI * g).sin().powf(0.7) * (0.85 + 0.15 * (t * 9.0 + k as f32).sin());
            // Se encogen al apagarse, como brasas.
            let lado = (2.5 + 5.0 * azar(k, 5)) * a;
            let halo = lado * 5.0 + 1.0;
            alrededor(&mut c, e, x, y, halo, |p, dx, dy| {
                let l = (1.0 - (dx * dx + dy * dy) / (halo * halo)).max(0.0);
                let l = 0.45 * a * l * l;
                *p = pixel([(p.r as f32 + 190.0 * l).min(254.0), (p.g as f32 + 60.0 * l).min(254.0), (p.b as f32 + 20.0 * l).min(254.0)]);
                let n = (lado + 0.5 - dx.abs()).clamp(0.0, 1.0) * (lado + 0.5 - dy.abs()).clamp(0.0, 1.0);
                if n > 0.0 {
                    mezcla(p, [255.0, 158.0, 92.0], n);
                }
            });
        }
        c
    }
}

/// Mueve la escena mientras exista el reloj que devuelve.
pub fn anima(v: &Ventana) -> Option<Rc<Timer>> {
    let mut escena = Escena::nueva(v.get_escena().to_rgb8()?)?;
    // Hacia dónde está el mouse, visto desde la cabeza de la rata.
    let mouse = Rc::new(Cell::new((0.0f32, 0.0f32)));
    v.window().on_winit_window_event({
        let mouse = mouse.clone();
        move |w, e| {
            match e {
                WindowEvent::CursorMoved { position, .. } => {
                    let f = w.scale_factor();
                    let ancho = w.size().width as f32 - BARRA * f;
                    let (x, y) = ((position.x as f32 - BARRA * f) / ancho, position.y as f32 / ancho);
                    mouse.set((((x - 0.70) * 2.2).clamp(-1.0, 1.0), ((y - 0.13) * 3.0).clamp(-1.0, 1.0)));
                }
                WindowEvent::CursorLeft { .. } => mouse.set((0.0, 0.0)),
                _ => {}
            }
            EventResult::Propagate
        }
    });
    let reloj = Rc::new(Timer::default());
    let (d, r) = (v.as_weak(), Rc::downgrade(&reloj));
    // Tiempo que lleva andando, hacia dónde ve ahora y cuánto cuesta un cuadro.
    let estado = RefCell::new((0.0f32, (0.0f32, 0.0f32), 0.004f32, Instant::now()));
    reloj.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let (Some(v), Some(r)) = (d.upgrade(), r.upgrade()) else { return };
        let w = v.window();
        let visible = w.with_winit_window(|w| w.has_focus() && w.is_minimized() != Some(true)).unwrap_or(false);
        let mut e = estado.borrow_mut();
        let ahora = Instant::now();
        let paso = (ahora - e.3).as_secs_f32().min(0.1);
        e.3 = ahora;
        if !visible || v.get_pantalla() != 0 || matches!(v.get_estado(), Estado::Abriendo | Estado::Jugando) {
            r.set_interval(Duration::from_millis(300));
            return;
        }
        e.0 += paso;
        let (m, s) = (mouse.get(), 1.0 - (-paso * 5.0).exp());
        e.1 .0 += (m.0 - e.1 .0) * s;
        e.1 .1 += (m.1 - e.1 .1) * s;
        let ancho = w.size().width as f32 - BARRA * w.scale_factor();
        escena.ajusta((ancho.round() as u32).clamp(320, 3840));
        let antes = Instant::now();
        v.set_escena(Image::from_rgb8(escena.cuadro(e.0, e.1)));
        // Nunca más de una octava parte de un núcleo: de 30 a 8 cuadros por segundo.
        e.2 += (antes.elapsed().as_secs_f32() - e.2) * 0.1;
        r.set_interval(Duration::from_secs_f32((e.2 * 8.0).clamp(0.033, 0.125)));
    });
    Some(reloj)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn escena() -> Escena {
        let o = Image::load_from_data(include_bytes!("../ui/img/escena-viva.jpg"), Some("jpg")).unwrap();
        Escena::nueva(o.to_rgb8().unwrap()).unwrap()
    }

    #[test]
    fn se_mueve_a_cualquier_tamano() {
        let mut e = escena();
        for w in [320, 1044, 1566] {
            e.ajusta(w);
            let (a, b) = (e.cuadro(0.0, (-1.0, -1.0)), e.cuadro(5.1, (1.0, 1.0)));
            assert_eq!((a.width(), a.height()), (w, w * 9 / 16));
            assert!(a.as_slice() != b.as_slice());
        }
        // Horas abierto, sin salirse de la imagen.
        e.cuadro(90_000.0, (1.0, -1.0));
    }

    /// Con ZAZA_CUADROS=carpeta guarda cuadros para verlos y dice cuánto tardan.
    #[test]
    fn guarda_cuadros() {
        let Ok(d) = std::env::var("ZAZA_CUADROS") else { return };
        let mut e = escena();
        e.ajusta(1044);
        let antes = Instant::now();
        let todos: Vec<_> = (0..240)
            .map(|i| {
                let t = i as f32 / 30.0;
                e.cuadro(t, ((t * 0.8).sin(), 0.6 * (t * 1.3).cos()))
            })
            .collect();
        println!("{:.1} ms por cuadro", antes.elapsed().as_secs_f32() * 1000.0 / 240.0);
        for (i, c) in todos.iter().enumerate() {
            let mut b = format!("P6 {} {} 255\n", c.width(), c.height()).into_bytes();
            b.extend(c.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]));
            std::fs::write(format!("{d}/{i:03}.ppm"), b).unwrap();
        }
    }
}
