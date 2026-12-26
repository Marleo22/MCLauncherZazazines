//! La primera vez, copia de la instalación de CurseForge lo que es del
//! jugador: controles, mapas, configuraciones y shaders. La original no se toca.

use crate::{
    manifiesto::{revisa_ruta, Manifiesto, Remoto},
    Rutas,
};
use anyhow::{bail, Context, Result};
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

/// La 0.1.5 dejaba la marca vacía y no ponía las imágenes del menú.
const HECHO: &str = "2";

fn marca_base(r: &Rutas) -> PathBuf {
    r.base.join("modpack")
}

/// El modpack oficial solo hace falta si no había una instalación de donde
/// copiar, y se pone una sola vez: después las configuraciones son del jugador.
pub fn falta_base<'a>(m: &'a Manifiesto, r: &Rutas, carpetas: &[PathBuf]) -> Option<&'a Remoto> {
    let b = m.base.as_ref()?;
    if fs::read_to_string(marca_base(r)).is_ok_and(|t| t == HECHO) {
        return None;
    }
    let copiado = match fs::read_to_string(marca(r)) {
        Ok(de) => !de.is_empty(),
        Err(_) => elige(m, carpetas).is_some(),
    };
    (!copiado).then_some(b)
}

const DEL_MODPACK: [&str; 6] =
    ["config", "defaultconfigs", "kubejs", "resourcepacks", "shaderpacks", "mybossfightmusic"];

/// Saca del modpack lo que no son mods. Si ya había una configuración, queda
/// una copia en `config-anterior`; lo demás que ya exista no se toca.
pub fn pon_base(zip: &Path, r: &Rutas, m: &Manifiesto) -> Result<()> {
    let mut z = zip::ZipArchive::new(fs::File::open(zip)?)?;
    // Si ya se puso con la 0.1.5, solo se agrega lo que falte.
    let repaso = marca_base(r).exists();
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut f = z.by_index(i)?;
        let Some(ruta) = f.name().strip_prefix("overrides/").map(str::to_string) else { continue };
        let carpeta = ruta.split('/').next().unwrap_or("");
        let minus = ruta.to_lowercase();
        // El menú del modpack usa imágenes sueltas en la carpeta del juego.
        let imagen = !ruta.contains('/') && [".png", ".jpg"].iter().any(|t| minus.ends_with(t));
        let programa = [".exe", ".dll", ".bat", ".cmd", ".ps1", ".vbs", ".jar"];
        // El prefijo hace que se revise también lo que no es una carpeta de mods.
        if f.is_dir()
            // Lo que ya manda la lista no se cambia por lo del modpack.
            || m.archivos.iter().any(|x| x.ruta.eq_ignore_ascii_case(&ruta))
            || !(imagen || DEL_MODPACK.contains(&carpeta))
            || programa.iter().any(|p| minus.ends_with(p))
            || revisa_ruta(&format!("config/{ruta}")).is_err()
        {
            continue;
        }
        total += f.size();
        if total > 1 << 30 {
            bail!("El modpack pesa más de lo esperado.");
        }
        let a = r.juego().join(&ruta);
        if a.exists() {
            if repaso || carpeta != "config" {
                continue;
            }
            let guardada = r.base.join("config-anterior").join(&ruta);
            if !guardada.exists() {
                copia(&a, &guardada)?;
            }
        }
        fs::create_dir_all(a.parent().unwrap())?;
        let mut n = a.file_name().unwrap_or_default().to_os_string();
        n.push(".copiando");
        let temporal = a.with_file_name(n);
        std::io::copy(&mut f, &mut fs::File::create(&temporal)?)?;
        fs::rename(&temporal, &a)?;
    }
    fs::write(marca_base(r), HECHO)?;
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
