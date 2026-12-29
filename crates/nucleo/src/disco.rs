//! Que quepa todo antes de empezar a bajar.

use crate::{sincroniza::Plan, Rutas};
use anyhow::{bail, Result};
use std::path::Path;

const MB: u64 = 1 << 20;
/// Forge baja y arma sus archivos aparte, en `.minecraft`.
const FORGE: u64 = 600 * MB;
/// Para que Windows y el juego no se queden en cero.
const HOLGURA: u64 = 200 * MB;

fn necesita(p: &Plan, base: u64, forge: bool, bajado: u64) -> u64 {
    // El zip del modpack se baja y además se abre.
    let n = p.bytes() + base * 3 + if forge { FORGE } else { 0 };
    match n {
        0 => 0,
        n => n.saturating_sub(bajado) + HOLGURA,
    }
}

fn cuanto(b: u64) -> String {
    match b.div_ceil(MB) {
        m if m < 1000 => format!("{m} MB"),
        m => format!("{:.1} GB", m as f64 / 1024.0),
    }
}

fn revisa(necesita: u64, libre: Option<u64>) -> Result<()> {
    match libre {
        Some(l) if l < necesita => bail!(
            "No cabe en tu disco: se necesitan {} y quedan {}. Borra algo que no uses, por ejemplo juegos o descargas viejas, y toca Reintentar.",
            cuanto(necesita),
            cuanto(l)
        ),
        _ => Ok(()),
    }
}

pub fn cabe(r: &Rutas, p: &Plan, base: u64, forge: bool) -> Result<()> {
    // Lo que quedó de una descarga en pausa ya ocupa su lugar.
    let bajado = std::fs::read_dir(r.descargas()).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
    revisa(necesita(p, base, forge, bajado), libre(&r.base))
}

/// Que quepan `bytes` en el disco de esa carpeta.
pub fn alcanza(p: &Path, bytes: u64) -> Result<()> {
    revisa(if bytes == 0 { 0 } else { bytes + HOLGURA }, libre(p))
}

/// Lo libre en el disco de esa carpeta. Si no se puede saber, no estorba.
#[cfg(windows)]
pub fn libre(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(carpeta: *const u16, mio: *mut u64, total: *mut u64, todo: *mut u64) -> i32;
    }
    let p: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    // SAFETY: el texto termina en cero y `n` es una variable local.
    let ok = unsafe { GetDiskFreeSpaceExW(p.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(n)
}

#[cfg(not(windows))]
pub fn libre(_: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn avisa_solo_si_no_cabe() {
        let nada = Plan::default();
        assert_eq!(necesita(&nada, 0, false, 0), 0);
        assert!(revisa(0, Some(0)).is_ok());
        assert_eq!(necesita(&nada, 40 * MB, true, 0), 920 * MB);
        // Una descarga en pausa cuenta a favor.
        assert_eq!(necesita(&nada, 40 * MB, true, 100 * MB), 820 * MB);
        assert!(revisa(920 * MB, None).is_ok() && revisa(920 * MB, Some(920 * MB)).is_ok());
        let e = revisa(1900 * MB, Some(300 * MB)).unwrap_err().to_string();
        assert!(e.contains("se necesitan 1.9 GB y quedan 300 MB"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_dice_lo_libre() {
        assert!(libre(&std::env::temp_dir()).unwrap() > MB);
        assert!(libre(Path::new(r"Q:\no existe")).is_none());
    }
}
