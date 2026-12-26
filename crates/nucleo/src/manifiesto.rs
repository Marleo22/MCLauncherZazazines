//! La lista de lo que debe tener cada jugador.

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const FORMATO: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifiesto {
    pub formato: u32,
    /// Sube en cada publicación. Impide que alguien sirva una lista vieja.
    pub numero: u64,
    pub version: String,
    pub minecraft: String,
    pub forge: String,
    /// Instalador oficial de Forge.
    pub instalador: Remoto,
    /// Java portátil (zip) para correr ese instalador si la PC no tiene uno.
    pub java: Remoto,
    /// Modpack oficial: de ahí salen las configuraciones y la música para quien
    /// no lo tiene instalado. Los launchers viejos lo ignoran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Remoto>,
    /// El propio launcher, para que se actualice solo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launcher: Option<Propio>,
    #[serde(default)]
    pub novedades: Vec<Novedad>,
    pub archivos: Vec<Archivo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Remoto {
    pub url: String,
    pub sha256: String,
    pub tamano: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Propio {
    /// Como `0.1.9`.
    pub version: String,
    #[serde(flatten)]
    pub remoto: Remoto,
}

/// `0.1.10` es mayor que `0.1.9`.
pub fn numeros(v: &str) -> Option<[u32; 3]> {
    let n: Vec<u32> = v.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    n.try_into().ok()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Novedad {
    pub fecha: String,
    pub titulo: String,
    pub texto: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Archivo {
    /// Dentro de la carpeta del juego y con `/`, por ejemplo `mods/doki.jar`.
    pub ruta: String,
    pub sha256: String,
    pub tamano: u64,
    #[serde(flatten)]
    pub origen: Origen,
    /// Para configuraciones: se pone una vez y luego es del jugador.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo_si_falta: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Origen {
    /// Descarga directa.
    Url(String),
    /// El autor no permite bajarlo desde otros launchers: se busca en la PC y,
    /// si no está, el jugador lo baja de esta página.
    Pagina(String),
}

impl Manifiesto {
    pub fn lee(datos: &[u8]) -> Result<Self> {
        #[derive(Deserialize)]
        struct Cabeza {
            formato: u32,
        }
        let c: Cabeza = serde_json::from_slice(datos)?;
        if c.formato != FORMATO {
            bail!("Esta actualización necesita un launcher más nuevo.");
        }
        let m: Self = serde_json::from_slice(datos)?;
        m.revisa()?;
        Ok(m)
    }

    /// Aunque venga firmado, un error al publicar no debe tocar nada fuera de
    /// la carpeta del juego.
    pub fn revisa(&self) -> Result<()> {
        for v in [&self.minecraft, &self.forge] {
            if v.is_empty() || !v.chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)) {
                bail!("Versión no válida: {v}");
            }
        }
        for r in [&self.instalador, &self.java].into_iter().chain(&self.base).chain(self.launcher.as_ref().map(|l| &l.remoto)) {
            revisa_url(&r.url)?;
            revisa_sha(&r.sha256)?;
        }
        if let Some(l) = self.launcher.as_ref().filter(|l| numeros(&l.version).is_none()) {
            bail!("Versión del launcher no válida: {}", l.version);
        }
        let mut vistos = HashSet::new();
        for a in &self.archivos {
            revisa_ruta(&a.ruta)?;
            revisa_sha(&a.sha256)?;
            let (Origen::Url(u) | Origen::Pagina(u)) = &a.origen;
            revisa_url(u)?;
            // Windows no distingue mayúsculas.
            if !vistos.insert(a.ruta.to_lowercase()) {
                bail!("Archivo repetido en la lista: {}", a.ruta);
            }
        }
        Ok(())
    }

    /// Nombre con el que Forge se registra en el launcher oficial.
    pub fn id_forge(&self) -> String {
        format!("{}-forge-{}", self.minecraft, self.forge)
    }
}

fn revisa_sha(s: &str) -> Result<()> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        bail!("Huella no válida: {s}");
    }
    Ok(())
}

pub fn revisa_url(u: &str) -> Result<()> {
    if u.starts_with("https://") || u.starts_with("http://127.0.0.1:") {
        return Ok(());
    }
    bail!("Dirección no segura: {u}")
}

/// Carpetas que el launcher puede tocar. `saves`, `screenshots` y los mapas
/// del jugador quedan fuera a propósito.
const CARPETAS: [&str; 7] =
    ["mods", "config", "defaultconfigs", "kubejs", "resourcepacks", "shaderpacks", "tacz"];
const SUELTOS: [&str; 2] = ["options.txt", "servers.dat"];

pub fn revisa_ruta(r: &str) -> Result<()> {
    let mal = || anyhow::anyhow!("Ruta no permitida: {r}");
    let partes: Vec<&str> = r.split('/').collect();
    for p in &partes {
        let base = p.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let reservado = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((base.starts_with("COM") || base.starts_with("LPT"))
                && base.len() == 4
                && base.ends_with(|c: char| c.is_ascii_digit()));
        if p.is_empty()
            || p.ends_with(['.', ' '])
            || reservado
            || p.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
        {
            return Err(mal());
        }
    }
    match partes.as_slice() {
        [uno] if SUELTOS.contains(uno) => Ok(()),
        [carpeta, _, ..] if CARPETAS.contains(carpeta) => Ok(()),
        _ => Err(mal()),
    }
}
