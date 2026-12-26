//! La primera vez, copia de la instalación de CurseForge lo que es del
//! jugador: controles, mapas, configuraciones y shaders. La original no se toca.

use crate::{manifiesto::Manifiesto, Rutas};
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Se quedan donde están: mods (los pone el launcher), mundos y capturas (pesan
/// mucho), y lo que es de la app de CurseForge o basura.
const NO: [&str; 9] = [
    "mods",
    "saves",
    "screenshots",
    "logs",
    "crash-reports",
    "downloads",
    "minecraftinstance.json",
    "manifest.json",
    "modlist.html",
];

fn marca(r: &Rutas) -> PathBuf {
    r.base.join("importado")
}

/// La instalación que más se parece al servidor; si empatan, la última usada.
pub fn elige(m: &Manifiesto, carpetas_mods: &[PathBuf]) -> Option<PathBuf> {
    let lista: HashSet<&str> =
        m.archivos.iter().filter_map(|a| a.ruta.strip_prefix("mods/")).collect();
    let uso = |i: &Path| {
        fs::metadata(i.join("options.txt"))
            .and_then(|d| d.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH)
    };
    carpetas_mods
        .iter()
        .filter(|c| c.file_name().is_some_and(|n| n == "mods"))
        .filter_map(|c| {
            let iguales = fs::read_dir(c)
                .ok()?
                .flatten()
                .filter(|e| e.file_name().to_str().is_some_and(|n| lista.contains(n)))
                .count();
            let i = c.parent()?.to_path_buf();
            // Menos de la mitad es otro modpack. Unos pocos mods de diferencia
            // no pesan más que cuál se usa de verdad.
            (iguales > 0 && iguales * 2 >= lista.len()).then(|| (iguales / 10, uso(&i), i))
        })
        .max()
        .map(|(_, _, i)| i)
}

pub fn falta(r: &Rutas) -> bool {
    !marca(r).exists()
}

/// Nunca pisa un archivo que ya exista. Si se corta, sigue la próxima vez.
pub fn importa(r: &Rutas, de: Option<&Path>) -> Result<()> {
    if let Some(de) = de {
        for e in fs::read_dir(de)? {
            let e = e?;
            let n = e.file_name().to_string_lossy().to_lowercase();
            if NO.contains(&n.as_str()) || n.ends_with(".log") {
                continue;
            }
            copia(&e.path(), &r.juego().join(e.file_name()))
                .context("No pude traer tus ajustes de CurseForge")?;
        }
    }
    fs::create_dir_all(&r.base)?;
    fs::write(marca(r), de.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default())?;
    Ok(())
}

fn copia(de: &Path, a: &Path) -> Result<()> {
    let t = fs::symlink_metadata(de)?.file_type();
    if t.is_dir() {
        fs::create_dir_all(a)?;
        for e in fs::read_dir(de)? {
            let e = e?;
            copia(&e.path(), &a.join(e.file_name()))?;
        }
    } else if t.is_file() && !a.exists() {
        if let Some(p) = a.parent() {
            fs::create_dir_all(p)?;
        }
        let mut n = a.file_name().unwrap_or_default().to_os_string();
        n.push(".copiando");
        let temporal = a.with_file_name(n);
        fs::copy(de, &temporal)?;
        fs::rename(&temporal, a)?;
    }
    Ok(())
}
