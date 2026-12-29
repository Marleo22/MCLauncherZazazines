//! Descargas con reintentos, que siguen donde se quedaron y se comprueban.

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub struct Red {
    agente: ureq::Agent,
}

impl Default for Red {
    fn default() -> Self {
        let c = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(60 * 30)))
            // Los certificados de Windows: varios antivirus revisan el tráfico.
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .user_agent("Zazalauncher")
            .http_status_as_error(false)
            .build();
        Self { agente: c.into() }
    }
}

pub fn huella(ruta: &Path) -> Result<String> {
    let mut f = File::open(ruta)?;
    let mut h = Sha256::new();
    let mut b = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            return Ok(hex(&h.finalize()));
        }
        h.update(&b[..n]);
    }
}

/// La que usa Mojang.
pub fn huella_mojang(ruta: &Path) -> Result<String> {
    Ok(hex(&sha1::Sha1::digest(fs::read(ruta)?)))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Estado y cuerpo. Un cuerpo que no es JSON queda en `Null`.
fn responde(r: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, serde_json::Value)> {
    let mut r = r.map_err(|_| anyhow!("No pude conectarme. Revisa tu internet."))?;
    let b = r.body_mut().with_config().limit(4 << 20).read_to_vec().context("Se cortó la conexión.")?;
    Ok((r.status().as_u16(), serde_json::from_slice(&b).unwrap_or_default()))
}

impl Red {
    pub fn formulario(&self, url: &str, datos: &[(&str, &str)]) -> Result<(u16, serde_json::Value)> {
        crate::manifiesto::revisa_url(url)?;
        responde(self.agente.post(url).header("Accept", "application/json").send_form(datos.iter().copied()))
    }

    pub fn json(&self, url: &str, datos: &serde_json::Value) -> Result<(u16, serde_json::Value)> {
        crate::manifiesto::revisa_url(url)?;
        let p = self.agente.post(url).header("Accept", "application/json").header("Content-Type", "application/json");
        responde(p.send(&serde_json::to_vec(datos)?[..]))
    }

    pub fn con_sesion(&self, url: &str, sesion: &str) -> Result<(u16, serde_json::Value)> {
        crate::manifiesto::revisa_url(url)?;
        responde(self.agente.get(url).header("Authorization", format!("Bearer {sesion}")).call())
    }

    /// Para archivos chicos, como el manifiesto.
    pub fn trae(&self, url: &str, limite: u64) -> Result<Vec<u8>> {
        crate::manifiesto::revisa_url(url)?;
        let mut r = self.agente.get(url).call().context("No pude conectarme. Revisa tu internet.")?;
        if r.status() != 200 {
            bail!("El sitio de actualizaciones respondió {}.", r.status().as_u16());
        }
        Ok(r.body_mut().with_config().limit(limite).read_to_vec()?)
    }

    /// Archivos de Minecraft, que se comprueban con sha1. Con `tamano` 0 no se
    /// conoce de antemano.
    pub fn trae_mojang(&self, url: &str, sha1: &str, tamano: u64, alto: &AtomicBool) -> Result<Vec<u8>> {
        let mut error = anyhow!("No se pudo descargar.");
        for intento in 0..5u32 {
            if intento > 0 {
                std::thread::sleep(Duration::from_millis(300 << intento));
            }
            if alto.load(Ordering::Relaxed) {
                bail!("Pausado.");
            }
            match self.trae(url, if tamano == 0 { 8 << 20 } else { tamano + 1 }) {
                Ok(d) if hex(&sha1::Sha1::digest(&d)) == sha1 => return Ok(d),
                Ok(_) => error = anyhow!("Un archivo llegó dañado."),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    /// Baja a `carpeta/<huella>` y devuelve esa ruta. `avance` recibe bytes
    /// nuevos, o negativos si hubo que empezar otra vez.
    pub fn baja(
        &self,
        url: &str,
        sha256: &str,
        tamano: u64,
        carpeta: &Path,
        alto: &AtomicBool,
        avance: &(dyn Fn(i64) + Sync),
    ) -> Result<PathBuf> {
        crate::manifiesto::revisa_url(url)?;
        fs::create_dir_all(carpeta)?;
        let listo = carpeta.join(sha256);
        if listo.is_file() {
            if huella(&listo)? == sha256 {
                avance(tamano as i64);
                return Ok(listo);
            }
            fs::remove_file(&listo)?;
        }
        let parte = carpeta.join(format!("{sha256}.parte"));
        let mut contado = 0i64;
        let mut error = anyhow!("No se pudo descargar.");
        for intento in 0..4u32 {
            if alto.load(Ordering::Relaxed) {
                bail!("Pausado.");
            }
            if intento > 0 {
                std::thread::sleep(Duration::from_millis(400 << intento));
            }
            match self.intenta(url, sha256, tamano, &parte, alto, avance, &mut contado) {
                Ok(()) => {
                    fs::rename(&parte, &listo)?;
                    return Ok(listo);
                }
                Err(e) => error = e,
            }
        }
        avance(-contado);
        Err(error)
    }

    #[allow(clippy::too_many_arguments)]
    fn intenta(
        &self,
        url: &str,
        sha256: &str,
        tamano: u64,
        parte: &Path,
        alto: &AtomicBool,
        avance: &(dyn Fn(i64) + Sync),
        contado: &mut i64,
    ) -> Result<()> {
        let mut hay = fs::metadata(parte).map(|m| m.len()).unwrap_or(0);
        if hay > tamano {
            fs::remove_file(parte)?;
            hay = 0;
        }
        if hay < tamano || tamano == 0 {
            let mut pide = self.agente.get(url);
            if hay > 0 {
                pide = pide.header("Range", format!("bytes={hay}-"));
            }
            let mut r = pide.call().context("Se cortó la conexión.")?;
            let f = match r.status().as_u16() {
                206 if hay > 0 => OpenOptions::new().append(true).open(parte)?,
                200 => {
                    hay = 0;
                    File::create(parte)?
                }
                s => bail!("La descarga respondió {s}."),
            };
            let mut f = f;
            avance(hay as i64 - *contado);
            *contado = hay as i64;
            let mut cuerpo = r.body_mut().as_reader();
            let mut b = vec![0u8; 1 << 16];
            loop {
                if alto.load(Ordering::Relaxed) {
                    bail!("Pausado.");
                }
                let n = cuerpo.read(&mut b).context("Se cortó la conexión.")?;
                if n == 0 {
                    break;
                }
                hay += n as u64;
                if hay > tamano {
                    drop(f);
                    fs::remove_file(parte)?;
                    bail!("El archivo descargado es más grande de lo esperado.");
                }
                f.write_all(&b[..n]).context("No pude guardar. ¿Queda espacio en el disco?")?;
                avance(n as i64);
                *contado += n as i64;
            }
            f.sync_all()?;
        } else {
            avance(hay as i64 - *contado);
            *contado = hay as i64;
        }
        if hay != tamano {
            bail!("La descarga llegó incompleta.");
        }
        if huella(parte)? != sha256 {
            fs::remove_file(parte)?;
            bail!("Un archivo llegó dañado.");
        }
        Ok(())
    }
}
