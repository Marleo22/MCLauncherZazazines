//! Une todo: revisar, actualizar, instalar Forge y preparar el perfil.

use crate::{
    ajustes::Ajustes,
    directo, disco,
    descarga::Red,
    escribe_seguro, firma, importar,
    manifiesto::{Archivo, Manifiesto, Remoto},
    oficial, sincroniza, Rutas,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Cuánto escribe el instalador de Forge 47.4 en una instalación completa.
const RENGLONES_FORGE: u64 = 35153;

/// La lista y su firma viajan en un solo archivo para que nunca se mezclen
/// las de dos publicaciones.
#[derive(Serialize, Deserialize)]
pub struct Sobre {
    pub datos: String,
    pub firma: String,
}

impl Sobre {
    pub fn abre(bytes: &[u8], publica: &str) -> Result<Manifiesto> {
        let s: Self =
            serde_json::from_slice(bytes).context("No entendí la lista de actualizaciones.")?;
        firma::verifica(publica, s.datos.as_bytes(), &s.firma)?;
        Manifiesto::lee(s.datos.as_bytes())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Etapa {
    Revisando,
    Descargando,
    Importando,
    Modpack,
    Cambiando,
    Java,
    BajandoForge,
    /// El total son renglones del instalador, no bytes.
    Forge,
    Minecraft,
    Perfil,
}

/// Lo que la ventana va mostrando.
pub trait Aviso: Sync {
    fn etapa(&self, e: Etapa, total: u64);
    fn avance(&self, bytes: i64);
}

#[derive(Debug)]
pub enum Fin {
    Listo,
    /// Hay que bajarlos a mano; al volver a intentar se encuentran solos.
    Faltan(Vec<Archivo>),
}

pub struct Motor {
    pub rutas: Rutas,
    pub minecraft: PathBuf,
    pub carpetas: Vec<PathBuf>,
    pub red: Red,
    pub url: String,
    pub publica: String,
}

impl Motor {
    fn guardada(&self) -> PathBuf {
        self.rutas.base.join("actualizacion.json")
    }

    /// Consulta la lista. El booleano dice si es la de internet (true) o la
    /// última guardada porque no hay conexión (false).
    pub fn consulta(&self) -> Result<(Manifiesto, bool)> {
        if self.url.is_empty() || self.publica.is_empty() {
            bail!("Este launcher todavía no tiene configurado de dónde actualizarse.");
        }
        match self.red.trae(&self.url, 8 << 20) {
            Ok(b) => {
                let m = Sobre::abre(&b, &self.publica)?;
                if m.numero < sincroniza::Estado::lee(&self.rutas).numero {
                    bail!("La lista de actualizaciones es más vieja que la que ya tienes.");
                }
                escribe_seguro(&self.guardada(), &b)?;
                Ok((m, true))
            }
            Err(e) => match fs::read(self.guardada()) {
                Ok(b) => Ok((Sobre::abre(&b, &self.publica)?, false)),
                Err(_) => Err(e),
            },
        }
    }

    pub fn forge_listo(&self, m: &Manifiesto) -> bool {
        let id = m.id_forge();
        let v = format!("{}-{}", m.minecraft, m.forge);
        self.minecraft.join(format!("versions/{id}/{id}.json")).is_file()
            && self
                .minecraft
                .join(format!("libraries/net/minecraftforge/forge/{v}/forge-{v}-client.jar"))
                .is_file()
    }

    pub fn al_dia(&self, m: &Manifiesto, directo: bool) -> Result<(bool, u64)> {
        sincroniza::recupera(&self.rutas)?;
        let p = sincroniza::planea(m, &self.rutas, false)?;
        let base = importar::falta_base(m, &self.rutas, &self.carpetas);
        let listo = p.vacio() && base.is_none()
            && self.forge_listo(m)
            && (!directo || self.java_listo(m).is_some() && directo::listo(&self.minecraft, m, &self.rutas));
        Ok((listo, p.bytes() + base.map_or(0, |b| b.tamano)))
    }

    pub fn actualiza(
        &self,
        m: &Manifiesto,
        a: &Ajustes,
        reparar: bool,
        alto: &AtomicBool,
        aviso: &dyn Aviso,
    ) -> Result<Fin> {
        aviso.etapa(Etapa::Revisando, 0);
        if a.directo {
            oficial::prepara(&self.minecraft)?;
        } else {
            oficial::revisa(&self.minecraft)?;
        }
        sincroniza::recupera(&self.rutas)?;
        let plan = sincroniza::planea(m, &self.rutas, reparar)?;
        // Se decide antes de importar y se pone después: lo del jugador manda.
        let base = importar::falta_base(m, &self.rutas, &self.carpetas);
        let forge = reparar || !self.forge_listo(m);
        disco::cabe(&self.rutas, &plan, base.as_ref().map_or(0, |b| b.tamano), !self.forge_listo(m))?;
        let av = |n| aviso.avance(n);
        aviso.etapa(Etapa::Descargando, plan.bytes());
        let faltan = sincroniza::descarga(&plan, &self.rutas, &self.red, &self.carpetas, alto, &av)?;
        if !faltan.is_empty() {
            return Ok(Fin::Faltan(faltan));
        }
        if importar::falta(&self.rutas) {
            aviso.etapa(Etapa::Importando, 0);
            let de = importar::elige(m, &self.carpetas);
            importar::importa(&self.rutas, de.as_deref())?;
        }
        if let Some(b) = base {
            aviso.etapa(Etapa::Modpack, b.tamano);
            let zip = self
                .red
                .baja(&b.url, &b.sha256, b.tamano, &self.rutas.descargas(), alto, &|n| aviso.avance(n))
                .context("No pude bajar las configuraciones del modpack")?;
            importar::pon_base(&zip, &self.rutas, m).context("No pude poner las configuraciones del modpack")?;
            let _ = fs::remove_file(&zip);
        }
        // Forge va antes del cambio: si falla, los mods siguen como estaban.
        if forge {
            self.instala_forge(m, alto, aviso)?;
        }
        if a.directo {
            self.java(m, alto, aviso)?;
            if reparar || !directo::listo(&self.minecraft, m, &self.rutas) {
                aviso.etapa(Etapa::Revisando, 0);
                let empieza = |n| aviso.etapa(Etapa::Minecraft, n);
                directo::baja(&self.minecraft, m, &self.rutas, &self.red, reparar, alto, &empieza, &av)?;
            }
        }
        aviso.etapa(Etapa::Cambiando, 0);
        sincroniza::aplica(m, &plan, &self.rutas)?;
        aviso.etapa(Etapa::Perfil, 0);
        oficial::pon_perfil(&self.minecraft, m, a, &self.rutas, &oficial::ahora())?;
        Ok(Fin::Listo)
    }

    fn instala_forge(&self, m: &Manifiesto, alto: &AtomicBool, aviso: &dyn Aviso) -> Result<()> {
        let java = self.java(m, alto, aviso)?;
        let taller = self.rutas.base.join("forge");
        aviso.etapa(Etapa::BajandoForge, m.instalador.tamano);
        let i = &m.instalador;
        let jar = self
            .red
            .baja(&i.url, &i.sha256, i.tamano, &taller, alto, &|n| aviso.avance(n))
            .context("No pude bajar Forge")?;
        let mut c = Command::new(java);
        c.arg("-jar").arg(&jar).arg("--installClient").arg(&self.minecraft).current_dir(&taller);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x0800_0000); // sin ventana negra
        }
        c.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
        aviso.etapa(Etapa::Forge, RENGLONES_FORGE);
        let perfil = oficial::PerfilForge::recuerda(&self.minecraft);
        let mut hijo = c.spawn().context("No pude abrir el instalador de Forge.")?;
        let mut errores = hijo.stderr.take().unwrap();
        let hilo = std::thread::spawn(move || {
            let mut b = vec![];
            let _ = errores.read_to_end(&mut b);
            b
        });
        let mut bitacora = vec![];
        let mut salida = BufReader::new(hijo.stdout.take().unwrap());
        while salida.read_until(b'\n', &mut bitacora)? > 0 {
            aviso.avance(1);
            if alto.load(Ordering::Relaxed) {
                let _ = hijo.kill();
                let _ = hijo.wait();
                perfil.restaura()?;
                bail!("Pausado.");
            }
        }
        let estado = hijo.wait()?;
        bitacora.extend(hilo.join().unwrap_or_default());
        let donde = taller.join("instalacion.log");
        fs::write(&donde, &bitacora)?;
        perfil.restaura()?;
        if !estado.success() || !self.forge_listo(m) {
            bail!("Forge no se pudo instalar. El detalle quedó en {}", donde.display());
        }
        fs::remove_file(&jar)?;
        Ok(())
    }

    /// El del launcher oficial o el que ya bajamos.
    pub fn java_listo(&self, m: &Manifiesto) -> Option<PathBuf> {
        oficial::javas(&self.minecraft).into_iter().find(|j| j.is_file()).or_else(|| busca_java(&self.casa_java(&m.java)))
    }

    fn casa_java(&self, z: &Remoto) -> PathBuf {
        self.rutas.java().join(&z.sha256[..12])
    }

    fn java(&self, m: &Manifiesto, alto: &AtomicBool, aviso: &dyn Aviso) -> Result<PathBuf> {
        self.java_listo(m).map_or_else(|| self.java_propio(&m.java, alto, aviso), Ok)
    }

    fn java_propio(&self, z: &Remoto, alto: &AtomicBool, aviso: &dyn Aviso) -> Result<PathBuf> {
        let casa = self.casa_java(z);
        aviso.etapa(Etapa::Java, z.tamano);
        let zip = self
            .red
            .baja(&z.url, &z.sha256, z.tamano, &self.rutas.java(), alto, &|n| aviso.avance(n))
            .context("No pude bajar Java")?;
        // Se abre aparte y se renombra al final: a medias no cuenta.
        let temporal = self.rutas.java().join("abriendo");
        if temporal.exists() {
            fs::remove_dir_all(&temporal)?;
        }
        zip::ZipArchive::new(fs::File::open(&zip)?)?.extract(&temporal)?;
        if casa.exists() {
            fs::remove_dir_all(&casa)?;
        }
        fs::rename(&temporal, &casa)?;
        fs::remove_file(&zip)?;
        busca_java(&casa).context("El Java descargado no trae lo que esperaba.")
    }
}

/// El zip trae una carpeta con la versión: `jdk-17.x-jre/bin/java.exe`.
fn busca_java(casa: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };
    fs::read_dir(casa).ok()?.flatten().map(|e| e.path().join(exe)).find(|p| p.is_file())
}
