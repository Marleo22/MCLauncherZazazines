//! Arma y firma una actualización a partir de una carpeta de juego.
//!
//!   zaza-publicar clave
//!   zaza-publicar arma <paquete.json> <carpeta del juego> <salida>

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use zaza_nucleo::{
    descarga::{hex, huella},
    firma,
    instalar::Sobre,
    manifiesto::{Archivo, Manifiesto, Novedad, Origen, Remoto, FORMATO},
};

const CLAVE: &str = "zaza.privada";

#[derive(Deserialize)]
struct Paquete {
    version: String,
    minecraft: String,
    forge: String,
    instalador: Remoto,
    java: Remoto,
    /// Dónde quedarán los archivos propios, terminado en `/`.
    base_propios: String,
    /// Ruta del archivo → de dónde sale. Lo que no esté aquí se busca en Modrinth.
    #[serde(default)]
    fuentes: BTreeMap<String, Fuente>,
    /// Mods que solo corren en el servidor: no van a los jugadores.
    #[serde(default)]
    solo_servidor: Vec<String>,
    /// Carpetas o archivos de configuración que sí se comparten. Hay que
    /// nombrarlos, porque una configuración del servidor puede tener claves.
    #[serde(default)]
    incluir: Vec<String>,
    /// Rutas que se ponen una vez y luego son del jugador.
    #[serde(default)]
    solo_si_falta: Vec<String>,
    #[serde(default)]
    novedades: Vec<Novedad>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fuente {
    /// Hecho por nosotros: se sube con la actualización.
    Propio,
    Url(String),
    Pagina(String),
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["clave"] => clave(),
        ["arma", p, j, s] => arma(Path::new(p), Path::new(j), Path::new(s)),
        _ => bail!("Uso:\n  zaza-publicar clave\n  zaza-publicar arma <paquete.json> <carpeta del juego> <salida>"),
    }
}

fn clave() -> Result<()> {
    use std::io::Write;
    let (privada, publica) = firma::nueva_clave();
    // create_new: nunca pisa una clave que ya exista.
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(CLAVE)
        .with_context(|| format!("Ya existe {CLAVE}, o no puedo escribir aquí"))?;
    f.write_all(privada.as_bytes())?;
    println!("Guardé la clave privada en {CLAVE}. No la compartas ni la subas.");
    println!("Clave pública, va en configuracion.json:\n{publica}");
    Ok(())
}

fn junta(raiz: &Path, d: &Path, v: &mut Vec<PathBuf>) -> Result<()> {
    for e in fs::read_dir(d)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_dir() {
            junta(raiz, &e.path(), v)?;
        } else if t.is_file() {
            v.push(e.path().strip_prefix(raiz)?.to_path_buf());
        }
    }
    Ok(())
}

fn arma(paquete: &Path, juego: &Path, salida: &Path) -> Result<()> {
    let mut p: Paquete = serde_json::from_slice(&fs::read(paquete)?)?;
    let privada = fs::read_to_string(CLAVE).context("Falta zaza.privada en esta carpeta")?;
    if salida.exists() && fs::read_dir(salida)?.next().is_some() {
        bail!("La carpeta de salida no está vacía: {}", salida.display());
    }
    let mut hallados = vec![];
    junta(juego, juego, &mut hallados)?;
    hallados.sort();

    let mut sha1s = HashMap::new();
    let mut rutas = vec![];
    for h in &hallados {
        let ruta = h.to_string_lossy().replace('\\', "/");
        let mod_ = ruta.starts_with("mods/") && ruta.ends_with(".jar") && ruta.matches('/').count() == 1;
        let compartido = p.incluir.iter().any(|i| {
            ruta.strip_prefix(i.trim_end_matches('/')).is_some_and(|r| r.is_empty() || r.starts_with('/'))
        });
        if p.solo_servidor.contains(&ruta) || !(mod_ || compartido || p.fuentes.contains_key(&ruta)) {
            continue;
        }
        if compartido && !p.fuentes.contains_key(&ruta) {
            p.fuentes.insert(ruta.clone(), Fuente::Propio);
        }
        if !p.fuentes.contains_key(&ruta) {
            sha1s.insert(ruta.clone(), hex(&Sha1::digest(fs::read(juego.join(h))?)));
        }
        rutas.push(ruta);
    }
    if let Some(s) = p.fuentes.keys().chain(&p.solo_si_falta).find(|k| !rutas.contains(k)) {
        bail!("paquete.json habla de {s}, pero no está en la carpeta.");
    }
    let modrinth = busca_modrinth(sha1s.values().collect())?;
    let curseforge = busca_curseforge(&p, &rutas, juego)?;

    let mut archivos = vec![];
    let mut sin_fuente = vec![];
    let mut propios = vec![];
    let mut a_mano = vec![];
    for ruta in &rutas {
        let real = juego.join(ruta);
        let sha256 = huella(&real)?;
        let origen = match p.fuentes.get(ruta) {
            Some(Fuente::Url(u)) => Origen::Url(u.clone()),
            Some(Fuente::Pagina(u)) => match curseforge.get(ruta) {
                Some(directo) => Origen::Url(directo.clone()),
                None => {
                    a_mano.push(ruta.clone());
                    Origen::Pagina(u.clone())
                }
            },
            Some(Fuente::Propio) => {
                propios.push((real.clone(), sha256.clone()));
                Origen::Url(format!("{}{sha256}", p.base_propios))
            }
            None => match modrinth.get(&sha1s[ruta]) {
                Some(u) => Origen::Url(u.clone()),
                None => {
                    sin_fuente.push(ruta.clone());
                    continue;
                }
            },
        };
        archivos.push(Archivo {
            ruta: ruta.clone(),
            sha256,
            tamano: fs::metadata(&real)?.len(),
            origen,
            solo_si_falta: p.solo_si_falta.contains(ruta),
        });
    }
    if !sin_fuente.is_empty() {
        bail!("No sé de dónde bajar estos archivos. Agrégalos en \"fuentes\":\n  {}", sin_fuente.join("\n  "));
    }

    let m = Manifiesto {
        formato: FORMATO,
        numero: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs(),
        version: p.version,
        minecraft: p.minecraft,
        forge: p.forge,
        instalador: p.instalador,
        java: p.java,
        novedades: p.novedades,
        archivos,
    };
    m.revisa()?;
    let datos = serde_json::to_string(&m)?;
    let firma = firma::firma(&privada, datos.as_bytes())?;
    fs::create_dir_all(salida)?;
    for (de, sha) in propios {
        fs::copy(de, salida.join(sha))?;
    }
    fs::write(salida.join("actualizacion.json"), serde_json::to_vec(&Sobre { datos, firma })?)?;
    if !a_mano.is_empty() {
        println!("Quedan {} para bajar a mano:\n  {}", a_mano.len(), a_mano.join("\n  "));
    }
    println!("Lista: {} archivos. Sube todo lo que hay en {}", m.archivos.len(), salida.display());
    Ok(())
}

fn busca_modrinth(sha1s: Vec<&String>) -> Result<HashMap<String, String>> {
    #[derive(Deserialize)]
    struct Version {
        files: Vec<Fichero>,
    }
    #[derive(Deserialize)]
    struct Fichero {
        url: String,
        hashes: HashMap<String, String>,
    }
    if sha1s.is_empty() {
        return Ok(HashMap::new());
    }
    let api = std::env::var("ZAZA_MODRINTH").unwrap_or("https://api.modrinth.com".into());
    let r: HashMap<String, Version> = ureq::post(format!("{api}/v2/version_files"))
        .header("User-Agent", "Zazalauncher")
        .send_json(serde_json::json!({ "hashes": sha1s, "algorithm": "sha1" }))
        .context("No pude preguntarle a Modrinth")?
        .body_mut()
        .read_json()?;
    Ok(r.into_iter()
        .filter_map(|(h, v)| {
            let f = v.files.into_iter().find(|f| f.hashes.get("sha1") == Some(&h))?;
            Some((h, f.url))
        })
        .collect())
}

/// Con una clave de CurseForge, cambia las páginas por descargas directas. La
/// clave solo se usa aquí, al publicar: nunca llega al launcher. Si el autor
/// bloqueó su mod para otros programas, CurseForge no da enlace y queda a mano.
fn busca_curseforge(p: &Paquete, rutas: &[String], juego: &Path) -> Result<HashMap<String, String>> {
    #[derive(Deserialize)]
    struct Respuesta {
        data: Vec<Fichero>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fichero {
        id: u64,
        download_url: Option<String>,
        hashes: Vec<Hash>,
    }
    #[derive(Deserialize)]
    struct Hash {
        value: String,
    }
    let clave = std::env::var("CURSEFORGE_API_KEY").unwrap_or_default();
    let ids: HashMap<u64, &String> = rutas
        .iter()
        .filter_map(|r| match p.fuentes.get(r)? {
            Fuente::Pagina(u) if u.starts_with("https://www.curseforge.com/") => {
                Some((u.rsplit_once("/files/")?.1.trim_end_matches('/').parse().ok()?, r))
            }
            _ => None,
        })
        .collect();
    if clave.is_empty() || ids.is_empty() {
        return Ok(HashMap::new());
    }
    let api = std::env::var("ZAZA_CURSEFORGE").unwrap_or("https://api.curseforge.com".into());
    let r: Respuesta = ureq::post(format!("{api}/v1/mods/files"))
        .header("x-api-key", clave.trim())
        .send_json(serde_json::json!({ "fileIds": ids.keys().collect::<Vec<_>>() }))
        .context("CurseForge no aceptó la consulta. Revisa CURSEFORGE_API_KEY")?
        .body_mut()
        .read_json()?;
    let mut v = HashMap::new();
    for f in r.data {
        let (Some(ruta), Some(url)) = (ids.get(&f.id), f.download_url) else { continue };
        let sha1 = hex(&Sha1::digest(fs::read(juego.join(ruta))?));
        if f.hashes.iter().any(|h| h.value.eq_ignore_ascii_case(&sha1)) {
            v.insert(ruta.to_string(), url.replace(' ', "%20"));
        } else {
            println!("Ojo: {ruta} no es el mismo archivo que está en su página.");
        }
    }
    Ok(v)
}
