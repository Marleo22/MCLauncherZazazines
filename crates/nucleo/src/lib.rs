//! Todo lo que hace el launcher sin ventana: leer el manifiesto firmado,
//! actualizar los archivos, instalar Forge y preparar el launcher oficial.

pub mod ajustes;
pub mod cuenta;
pub mod descarga;
pub mod directo;
pub mod disco;
pub mod equipo;
pub mod fallos;
pub mod firma;
pub mod graficos;
pub mod importar;
pub mod instalar;
pub mod manifiesto;
pub mod oficial;
pub mod partida;
pub mod propio;
pub mod sincroniza;

use std::path::{Path, PathBuf};

/// Carpetas propias del launcher. No se mezclan con `.minecraft`.
#[derive(Clone, Debug)]
pub struct Rutas {
    pub base: PathBuf,
}

impl Rutas {
    pub fn nuevas(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    /// `%APPDATA%\Zazalauncher` en Windows; `~/.zazalauncher` en lo demás.
    pub fn del_usuario() -> anyhow::Result<Self> {
        Ok(Self::nuevas(match std::env::var_os("APPDATA") {
            Some(a) => PathBuf::from(a).join("Zazalauncher"),
            None => casa()?.join(".zazalauncher"),
        }))
    }

    /// Carpeta del juego: mods, configuración, mapas y capturas.
    pub fn juego(&self) -> PathBuf {
        self.base.join("juego")
    }
    pub fn descargas(&self) -> PathBuf {
        self.base.join("descargas")
    }
    pub fn respaldo(&self) -> PathBuf {
        self.base.join("respaldo")
    }
    pub fn java(&self) -> PathBuf {
        self.base.join("java")
    }
    pub fn estado(&self) -> PathBuf {
        self.base.join("estado.json")
    }
    pub fn cambio(&self) -> PathBuf {
        self.base.join("cambio.json")
    }
    pub fn ajustes(&self) -> PathBuf {
        self.base.join("ajustes.json")
    }
}

pub fn casa() -> anyhow::Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("No encontré tu carpeta de usuario."))
}

/// Escribe en un archivo aparte y lo cambia de nombre, para que un apagón
/// nunca deje un archivo a medias.
pub fn escribe_seguro(ruta: &Path, datos: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    if let Some(p) = ruta.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut nombre = ruta.file_name().unwrap_or_default().to_os_string();
    nombre.push(".nuevo");
    let temporal = ruta.with_file_name(nombre);
    let mut f = std::fs::File::create(&temporal)?;
    f.write_all(datos)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&temporal, ruta)?;
    Ok(())
}
