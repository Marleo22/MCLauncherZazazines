//! Cuándo empieza y cuándo termina una partida, para el botón "Jugando".

use crate::oficial::Procesos;
use std::path::Path;
use std::time::{Duration, Instant};

/// Lo que se ve en un momento.
#[derive(Clone, Copy, Default)]
struct Vista {
    launcher: bool,
    juego: bool,
    /// Si el juego muestra su ventana. Fuera de Windows no se sabe.
    ventana: Option<bool>,
}

#[derive(Default)]
struct Cuenta {
    vio_launcher: bool,
    vio_juego: bool,
    vio_ventana: bool,
    /// Desde cuándo parece que ya no hay partida.
    sin: Option<Duration>,
}

impl Cuenta {
    /// Devuelve si la partida ya terminó.
    fn paso(&mut self, ahora: Duration, v: Vista) -> bool {
        self.vio_launcher |= v.launcher;
        self.vio_juego |= v.juego;
        self.vio_ventana |= v.ventana == Some(true);
        let (sigue, espera) = if self.vio_ventana {
            // Java sigue un rato apagándose después de cerrar la ventana.
            (v.juego && v.ventana == Some(true), 400)
        } else if self.vio_juego {
            (v.juego, 0)
        } else if self.vio_launcher {
            // Cerraron el launcher oficial sin jugar.
            (v.launcher, 8_000)
        } else {
            (false, 60_000)
        };
        if sigue {
            self.sin = None;
            return false;
        }
        let desde = *self.sin.get_or_insert(ahora);
        ahora - desde >= Duration::from_millis(espera)
    }
}

/// Espera a que termine la partida. `antes` son los juegos que ya estaban
/// abiertos: uno que se quedó cerrándose no cuenta. `mio` es el que abrimos
/// nosotros, si no fue el launcher oficial. Avisa cuando el juego se ve.
/// Devuelve si el juego empezó pero se cerró sin enseñar su ventana.
pub fn espera(carpeta: &Path, antes: &[u32], mio: Option<u32>, abrio: impl FnOnce()) -> bool {
    let (mut p, mut c, empezo) = (Procesos::default(), Cuenta::default(), Instant::now());
    let (mut mios, mut abrio) = (Vec::from_iter(mio), Some(abrio));
    // Aunque truene antes de la primera mirada, sí hubo juego.
    c.vio_juego = mio.is_some();
    loop {
        let mut v = Vista::default();
        // Con el juego abierto solo se mira ese proceso: no le quita nada.
        if mios.is_empty() && mio.is_none() {
            let a = p.mira(carpeta);
            v.launcher = a.launcher;
            mios = a.juego.into_iter().filter(|j| !antes.contains(j)).collect();
        } else {
            mios = p.vivos(&mios);
        }
        v.juego = !mios.is_empty();
        v.ventana = con_ventana(&mios);
        if v.juego && v.ventana != Some(false) {
            if let Some(f) = abrio.take() {
                f();
            }
        }
        if c.paso(empezo.elapsed(), v) {
            return v.ventana.is_some() && c.vio_juego && !c.vio_ventana;
        }
        std::thread::sleep(Duration::from_millis(if c.vio_juego { 250 } else { 1000 }));
    }
}

#[cfg(not(windows))]
fn con_ventana(_: &[u32]) -> Option<bool> {
    None
}

/// Una ventana minimizada también cuenta como visible.
#[cfg(windows)]
fn con_ventana(pids: &[u32]) -> Option<bool> {
    use std::ffi::c_void;
    type Ventana = *mut c_void;
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(f: extern "system" fn(Ventana, isize) -> i32, dato: isize) -> i32;
        fn GetWindowThreadProcessId(v: Ventana, pid: *mut u32) -> u32;
        fn IsWindowVisible(v: Ventana) -> i32;
    }
    struct Busca<'a> {
        pids: &'a [u32],
        hay: bool,
    }
    extern "system" fn mira(v: Ventana, dato: isize) -> i32 {
        // SAFETY: `dato` es el `Busca` de abajo, vivo mientras dura EnumWindows.
        let b = unsafe { &mut *(dato as *mut Busca) };
        let mut pid = 0;
        // SAFETY: `v` la da Windows y `pid` es una variable local.
        b.hay = unsafe {
            GetWindowThreadProcessId(v, &mut pid);
            b.pids.contains(&pid) && IsWindowVisible(v) != 0
        };
        !b.hay as i32
    }
    let mut b = Busca { pids, hay: false };
    // SAFETY: EnumWindows llama a `mira` solo antes de regresar.
    unsafe { EnumWindows(mira, &mut b as *mut Busca as isize) };
    Some(b.hay)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn corre(c: &mut Cuenta, ms: u64, launcher: bool, juego: bool, ventana: Option<bool>) -> bool {
        c.paso(Duration::from_millis(ms), Vista { launcher, juego, ventana })
    }

    #[test]
    fn termina_al_cerrar_la_ventana() {
        let c = &mut Cuenta::default();
        assert!(!corre(c, 0, false, false, Some(false)));
        assert!(!corre(c, 5_000, true, false, Some(false)));
        // Entre el launcher oficial y el juego hay un hueco.
        assert!(!corre(c, 9_000, false, false, Some(false)));
        // Cargando, todavía sin ventana.
        assert!(!corre(c, 12_000, false, true, Some(false)));
        assert!(!corre(c, 60_000, false, true, Some(false)));
        assert!(!corre(c, 61_000, false, true, Some(true)));
        // Un parpadeo no cuenta.
        assert!(!corre(c, 62_000, false, true, Some(false)));
        assert!(!corre(c, 62_250, false, true, Some(true)));
        // La ventana se fue, aunque Java siga apagándose.
        assert!(!corre(c, 90_000, false, true, Some(false)));
        assert!(corre(c, 90_500, false, true, Some(false)));
    }

    #[test]
    fn termina_si_no_llegan_a_jugar() {
        let c = &mut Cuenta::default();
        assert!(!corre(c, 0, true, false, None));
        assert!(!corre(c, 1_000, false, false, None));
        assert!(corre(c, 9_000, false, false, None));
        let c = &mut Cuenta::default();
        assert!(!corre(c, 0, false, false, None));
        assert!(!corre(c, 59_000, false, false, None));
        assert!(corre(c, 60_000, false, false, None));
        // Se cerró cargando, o no se sabe de ventanas.
        let c = &mut Cuenta::default();
        assert!(!corre(c, 0, false, true, None));
        assert!(corre(c, 250, false, false, None));
    }

    /// Un programa que quita su ventana y sigue vivo, como Java al cerrarse.
    #[cfg(windows)]
    #[test]
    fn nota_la_ventana_de_otro_programa() {
        let guion = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.Form; \
                     $f.Show(); $f.Refresh(); Start-Sleep 4; $f.Close(); Start-Sleep 30";
        let mut p = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", guion])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let hasta = |quiero: bool| {
            (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(100));
                con_ventana(&[p.id()]) == Some(quiero)
            })
        };
        let (salio, se_fue) = (hasta(true), hasta(false));
        let vivo = p.try_wait().unwrap().is_none();
        p.kill().unwrap();
        assert!(salio && se_fue && vivo, "{salio} {se_fue} {vivo}");
    }
}
