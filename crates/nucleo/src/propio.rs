//! El launcher se cambia a sí mismo por la versión que diga la lista firmada.

use crate::{
    descarga::{huella, Red},
    manifiesto::{numeros, Manifiesto, Propio},
    Rutas,
};
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// El launcher de la lista, solo si es más nuevo que este.
pub fn nuevo<'a>(m: &'a Manifiesto, version: &str, exe: &Path) -> Option<&'a Propio> {
    let p = m.launcher.as_ref()?;
    if numeros(&p.version)? <= numeros(version)? {
        return None;
    }
    // Si la versión estuviera mal puesta, no se cambia por sí mismo sin fin.
    (huella(exe).ok()? != p.remoto.sha256).then_some(p)
}

fn junto(exe: &Path, fin: &str) -> PathBuf {
    let mut n = exe.file_name().unwrap_or_default().to_os_string();
    n.push(fin);
    exe.with_file_name(n)
}

/// Baja el nuevo, comprueba su huella y lo deja en el lugar de `exe`.
pub fn cambia(p: &Propio, exe: &Path, r: &Rutas, red: &Red, avance: &(dyn Fn(i64) + Sync)) -> Result<()> {
    let q = &p.remoto;
    let bajado = red.baja(&q.url, &q.sha256, q.tamano, &r.descargas(), &AtomicBool::new(false), avance)?;
    let puesto = pon(&bajado, exe, &q.sha256);
    let _ = fs::remove_file(bajado);
    puesto
}

/// Windows no deja borrar un programa abierto, pero sí cambiarle el nombre.
fn pon(bajado: &Path, exe: &Path, sha256: &str) -> Result<()> {
    let (nuevo, viejo) = (junto(exe, ".nuevo"), junto(exe, ".viejo"));
    let r = (|| {
        fs::copy(bajado, &nuevo).context("No puedo escribir en la carpeta del launcher.")?;
        if huella(&nuevo)? != sha256 {
            bail!("El launcher nuevo no se copió bien.");
        }
        fs::set_permissions(&nuevo, fs::metadata(exe)?.permissions())?;
        let _ = fs::remove_file(&viejo);
        fs::rename(exe, &viejo).context("No pude apartar el launcher anterior.")?;
        if let Err(e) = fs::rename(&nuevo, exe) {
            fs::rename(&viejo, exe)?;
            return Err(e).context("No pude poner el launcher nuevo.");
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(&nuevo);
    }
    r
}

/// Quita el anterior. Puede tardar un momento en terminar de cerrarse.
pub fn limpia(exe: &Path) {
    let viejo = junto(exe, ".viejo");
    for _ in 0..20 {
        if !viejo.exists() || fs::remove_file(&viejo).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::manifiesto::Remoto;

    #[test]
    fn solo_si_es_mas_nuevo() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("z.exe");
        fs::write(&exe, "yo").unwrap();
        let con = |version: &str, sha256: String| Manifiesto {
            launcher: Some(Propio {
                version: version.into(),
                remoto: Remoto { url: "https://x/y".into(), sha256, tamano: 1 },
            }),
            formato: 1,
            numero: 1,
            version: String::new(),
            minecraft: "1.20.1".into(),
            forge: "47.4.10".into(),
            instalador: Remoto { url: "https://x/y".into(), sha256: "0".repeat(64), tamano: 1 },
            java: Remoto { url: "https://x/y".into(), sha256: "0".repeat(64), tamano: 1 },
            base: None,
            novedades: vec![],
            archivos: vec![],
        };
        let otro = || "a".repeat(64);
        assert!(nuevo(&con("0.1.10", otro()), "0.1.9", &exe).is_some());
        assert!(nuevo(&con("0.1.9", otro()), "0.1.9", &exe).is_none());
        assert!(nuevo(&con("0.1.8", otro()), "0.1.9", &exe).is_none());
        assert!(nuevo(&con("9.0.0", huella(&exe).unwrap()), "0.1.9", &exe).is_none());
        assert!(con("nueva", otro()).revisa().is_err());
        assert!(con("1.0.0", otro()).revisa().is_ok());
    }

    /// Duerme: es el "launcher abierto" de la prueba de abajo.
    #[test]
    #[ignore]
    fn duerme() {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    #[test]
    fn se_cambia_estando_abierto() {
        let t = tempfile::tempdir().unwrap();
        let exe = t.path().join("Zazalauncher (1).exe");
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let mut abierto = std::process::Command::new(&exe)
            .args(["--ignored", "--exact", "propio::pruebas::duerme"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        let bajado = t.path().join("bajado");
        fs::write(&bajado, "nuevo").unwrap();
        // Una huella que no es deja todo como estaba.
        let antes = huella(&exe).unwrap();
        assert!(pon(&bajado, &exe, &"0".repeat(64)).is_err());
        assert_eq!(huella(&exe).unwrap(), antes);
        assert!(!junto(&exe, ".nuevo").exists());

        pon(&bajado, &exe, &huella(&bajado).unwrap()).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"nuevo");
        assert!(abierto.try_wait().unwrap().is_none(), "seguía abierto");
        abierto.kill().unwrap();
        abierto.wait().unwrap();
        limpia(&exe);
        assert!(!junto(&exe, ".viejo").exists());
    }
}
