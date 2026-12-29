//! Arma y firma una actualización a partir de una carpeta de juego.
//!
//!   zaza-publicar clave
//!   zaza-publicar arma <paquete.json> <carpeta del juego> <salida>
//!   zaza-publicar cambia <lista actual> <salida> [--propio jar] [--pon jar]
//!                        [--quita mods/doki-*.jar] [--modpack url]
//!                        [--launcher 0.1.9=Zazalauncher.exe]
//!                        [--novedad "26 dic|Título|Texto"]
//!
//! `cambia` parte de la lista ya publicada: no necesita el modpack completo.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use zaza_nucleo::{
    descarga::{hex, huella, Red},
    firma,
    instalar::Sobre,
    manifiesto::{numeros, Archivo, Manifiesto, Novedad, Origen, Propio, Remoto, FORMATO},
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
    /// El .zip oficial del modpack en CurseForge.
    #[serde(default)]
    base: Option<Remoto>,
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
        ["cambia", l, s, resto @ ..] => cambia(Path::new(l), Path::new(s), Cambios::lee(resto)?),
        _ => bail!("Uso:\n  zaza-publicar clave\n  zaza-publicar arma <paquete.json> <carpeta del juego> <salida>\n  zaza-publicar cambia <lista> <salida> [--propio jar] [--pon jar] [--quita ruta] [--novedad \"fecha|título|texto\"]"),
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
    let nombres: Vec<String> = hallados.iter().map(|h| h.to_string_lossy().replace('\\', "/")).collect();
    abre_comodines(&mut p.fuentes, &nombres)?;

    let mut sha1s = HashMap::new();
    let mut rutas = vec![];
    for h in &hallados {
        let ruta = h.to_string_lossy().replace('\\', "/");
        let mod_ = ruta.starts_with("mods/") && ruta.ends_with(".jar") && ruta.matches('/').count() == 1;
        let compartido = p.incluir.iter().any(|i| {
            ruta.strip_prefix(i.trim_end_matches('/')).is_some_and(|r| r.is_empty() || r.starts_with('/'))
        });
        if p.solo_servidor.iter().any(|s| mismo_mod(s, &ruta)) || !(mod_ || compartido || p.fuentes.contains_key(&ruta)) {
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
    // Primero Modrinth; en CurseForge solo se busca lo que falte.
    let pendientes: Vec<String> = rutas
        .iter()
        .filter(|r| match p.fuentes.get(*r) {
            Some(Fuente::Pagina(_)) => true,
            Some(_) => false,
            None => !modrinth.contains_key(&sha1s[*r]),
        })
        .cloned()
        .collect();
    let mut curseforge = busca_curseforge(&pendientes, juego)?;

    let mut archivos = vec![];
    let mut sin_fuente = vec![];
    let mut propios = vec![];
    let mut a_mano = vec![];
    for ruta in &rutas {
        let real = juego.join(ruta);
        let sha256 = huella(&real)?;
        let origen = match p.fuentes.get(ruta) {
            Some(Fuente::Url(u)) => Origen::Url(u.clone()),
            Some(Fuente::Pagina(u)) => match curseforge.remove(ruta) {
                Some(o) => o,
                None => Origen::Pagina(u.clone()),
            },
            Some(Fuente::Propio) => {
                propios.push((real.clone(), sha256.clone()));
                Origen::Url(format!("{}{sha256}", p.base_propios))
            }
            None => match modrinth.get(&sha1s[ruta]) {
                Some(u) => Origen::Url(u.clone()),
                None => match curseforge.remove(ruta) {
                    Some(o) => o,
                    None => {
                        sin_fuente.push(ruta.clone());
                        continue;
                    }
                },
            },
        };
        if let Origen::Pagina(_) = origen {
            a_mano.push(ruta.clone());
        }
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
        base: p.base,
        launcher: None,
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

#[derive(Default)]
struct Cambios {
    propios: Vec<PathBuf>,
    pon: Vec<PathBuf>,
    quita: Vec<String>,
    modpack: Option<String>,
    /// Versión y .exe.
    launcher: Option<(String, PathBuf)>,
    /// Lo nuestro que no es un mod: dónde va y de dónde sale.
    archivos: Vec<(String, PathBuf)>,
    novedades: Vec<Novedad>,
}

impl Cambios {
    fn lee(a: &[&str]) -> Result<Self> {
        let mut c = Self::default();
        for par in a.chunks(2) {
            let [que, valor] = par else { bail!("A {} le falta su valor.", par[0]) };
            match *que {
                "--propio" => c.propios.push(valor.into()),
                "--pon" => c.pon.push(valor.into()),
                "--quita" => c.quita.push(valor.to_string()),
                "--modpack" => c.modpack = Some(valor.to_string()),
                "--launcher" => {
                    let (v, exe) = valor.split_once('=').context("El launcher va así: 0.1.9=C:\\Zazalauncher.exe")?;
                    c.launcher = Some((v.into(), exe.into()));
                }
                "--archivo" => {
                    let (ruta, de) = valor.split_once('=').context("El archivo va así: config/x.txt=C:\\x.txt")?;
                    if ruta.starts_with("mods/") {
                        bail!("Para un mod usa --propio.");
                    }
                    c.archivos.push((ruta.into(), de.into()));
                }
                "--novedad" => {
                    let v: Vec<&str> = valor.splitn(3, '|').map(str::trim).collect();
                    let [fecha, titulo, texto] = v[..] else { bail!("La novedad va así: fecha|título|texto") };
                    c.novedades.push(Novedad { fecha: fecha.into(), titulo: titulo.into(), texto: texto.into() });
                }
                _ => bail!("No conozco {que}"),
            }
        }
        if c.propios.is_empty() && c.pon.is_empty() && c.quita.is_empty() && c.modpack.is_none() && c.launcher.is_none() && c.archivos.is_empty() && c.novedades.is_empty() {
            bail!("No hay nada que cambiar.");
        }
        Ok(c)
    }
}

/// Donde quedan los archivos propios: siempre en la Release más reciente.
const PROPIOS: &str = "https://github.com/Marleo22/MCLauncherZazazines/releases/latest/download/";

fn cambia(lista: &Path, salida: &Path, c: Cambios) -> Result<()> {
    let privada = fs::read_to_string(CLAVE).context("Falta zaza.privada en esta carpeta")?;
    if salida.exists() && fs::read_dir(salida)?.next().is_some() {
        bail!("La carpeta de salida no está vacía: {}", salida.display());
    }
    let s: Sobre = serde_json::from_slice(&fs::read(lista)?).context("No pude leer la lista actual")?;
    // Solo se parte de una lista nuestra; de paso comprueba que la clave es la buena.
    firma::verifica(&firma::publica_de(&privada)?, s.datos.as_bytes(), &s.firma)
        .context("La lista actual no está firmada con esta zaza.privada")?;
    let mut m = Manifiesto::lee(s.datos.as_bytes())?;

    for q in &c.quita {
        let son: Vec<String> =
            m.archivos.iter().filter(|a| coincide(q, &a.ruta)).map(|a| a.ruta.clone()).collect();
        match &son[..] {
            [una] => {
                println!("- {una}");
                m.archivos.retain(|a| a.ruta != *una);
            }
            [] => bail!("{q} no está en la lista."),
            _ => bail!("{q} coincide con varios: {}", son.join(", ")),
        }
    }

    let mut propios = HashMap::new();
    for (jar, propio) in c.propios.iter().map(|p| (p, true)).chain(c.pon.iter().map(|p| (p, false))) {
        let nombre = jar.file_name().and_then(|n| n.to_str()).context("Nombre de archivo no válido")?;
        if !nombre.ends_with(".jar") {
            bail!("{nombre} no es un .jar");
        }
        let ruta = format!("mods/{nombre}");
        let sha256 = huella(jar)?;
        let origen = if propio {
            propios.insert(sha256.clone(), jar.clone());
            Origen::Url(format!("{PROPIOS}{sha256}"))
        } else {
            let sha1 = hex(&Sha1::digest(fs::read(jar)?));
            match busca_modrinth(vec![&sha1])?.remove(&sha1) {
                Some(u) => Origen::Url(u),
                None => busca_curseforge(&[nombre.to_string()], jar.parent().unwrap_or(Path::new("")))?
                    .remove(nombre)
                    .with_context(|| format!("{nombre} no está en Modrinth ni en CurseForge. Si es nuestro, usa --propio."))?,
            }
        };
        let a_mano = if matches!(origen, Origen::Pagina(_)) { "  (se baja a mano)" } else { "" };
        println!("+ {ruta}{a_mano}");
        // Mismo nombre: reemplaza al anterior.
        m.archivos.retain(|a| !a.ruta.eq_ignore_ascii_case(&ruta));
        m.archivos.push(Archivo { ruta, sha256, tamano: fs::metadata(jar)?.len(), origen, solo_si_falta: false });
    }
    for (ruta, de) in c.archivos {
        let sha256 = huella(&de)?;
        println!("+ {ruta}");
        m.archivos.retain(|a| !a.ruta.eq_ignore_ascii_case(&ruta));
        let origen = Origen::Url(format!("{PROPIOS}{sha256}"));
        m.archivos.push(Archivo { ruta, tamano: fs::metadata(&de)?.len(), origen, solo_si_falta: false, sha256: sha256.clone() });
        propios.insert(sha256, de);
    }
    if let Some(url) = c.modpack {
        let zip = Red::default().trae(&url, 500 << 20).context("No pude bajar el modpack")?;
        if !zip.starts_with(b"PK") {
            bail!("Ese enlace no es un .zip: {url}");
        }
        println!("+ configuraciones y música de {url}");
        m.base = Some(Remoto { sha256: hex(&Sha256::digest(&zip)), tamano: zip.len() as u64, url });
    }
    if let Some((version, exe)) = c.launcher {
        let (sha256, tamano) = (huella(&exe)?, fs::metadata(&exe)?.len());
        // Los launchers solo se cambian por una versión mayor.
        if let Some(l) = &m.launcher {
            if l.remoto.sha256 != sha256 && numeros(&version) <= numeros(&l.version) {
                bail!("El launcher publicado ya es {}. El nuevo necesita una versión mayor que {version}.", l.version);
            }
        }
        println!("+ Zazalauncher {version}");
        m.launcher = Some(Propio { version, remoto: Remoto { url: format!("{PROPIOS}{sha256}"), sha256: sha256.clone(), tamano } });
        propios.insert(sha256, exe);
    }
    m.archivos.sort_by(|a, b| a.ruta.cmp(&b.ruta));
    if !c.novedades.is_empty() {
        let viejas = std::mem::take(&mut m.novedades);
        m.novedades = c.novedades.into_iter().chain(viejas).take(3).collect();
    }
    // Nunca menor que el actual, aunque el reloj de esta PC esté mal: el
    // launcher rechaza las listas viejas.
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    m.numero = ahora.max(m.numero + 1);
    m.revisa()?;

    fs::create_dir_all(salida)?;
    // Los propios viven en la última Release: los que siguen se vuelven a subir.
    let red = Red::default();
    let mods = m.archivos.iter().filter_map(|a| match &a.origen {
        Origen::Url(u) => Some((a.ruta.as_str(), u, &a.sha256, a.tamano)),
        Origen::Pagina(_) => None,
    });
    let launcher = m.launcher.iter().map(|l| ("El launcher", &l.remoto.url, &l.remoto.sha256, l.remoto.tamano));
    for (nombre, u, sha256, tamano) in mods.chain(launcher).filter(|x| x.1.starts_with(PROPIOS)) {
        let destino = salida.join(sha256);
        match propios.get(sha256) {
            Some(jar) => fs::write(&destino, fs::read(jar)?)?,
            None => fs::write(&destino, red.trae(u, tamano + 1)?)?,
        }
        if huella(&destino)? != *sha256 {
            bail!("{nombre} llegó dañado.");
        }
    }
    let datos = serde_json::to_string(&m)?;
    let firma = firma::firma(&privada, datos.as_bytes())?;
    fs::write(salida.join("actualizacion.json"), serde_json::to_vec(&Sobre { datos, firma })?)?;
    println!("Lista: {} archivos.", m.archivos.len());
    Ok(())
}

/// Si es el mismo mod, en cualquier versión: `mods/vetas-1.0.0.jar` y
/// `mods/vetas-2.0.0.jar`. Igual que en publicar.ps1.
fn mismo_mod(a: &str, b: &str) -> bool {
    let nombre = |r: &str| {
        let corte = r.as_bytes().windows(2).position(|w| w[0] == b'-' && w[1].is_ascii_digit());
        r[..corte.unwrap_or(r.len())].to_lowercase()
    };
    nombre(a) == nombre(b)
}

/// Un solo `*`, que no cruza carpetas.
fn coincide(patron: &str, ruta: &str) -> bool {
    match patron.split_once('*') {
        None => patron == ruta,
        Some((a, b)) => ruta.strip_prefix(a).and_then(|r| r.strip_suffix(b)).is_some_and(|v| !v.contains('/')),
    }
}

/// `mods/doki-*.jar` vale para cualquier versión, pero solo puede haber una:
/// con dos del mismo mod, Forge no abre.
fn abre_comodines(fuentes: &mut BTreeMap<String, Fuente>, rutas: &[String]) -> Result<()> {
    let claves: Vec<String> = fuentes.keys().filter(|k| k.contains('*')).cloned().collect();
    for k in claves {
        let son: Vec<&String> = rutas.iter().filter(|r| coincide(&k, r)).collect();
        match son[..] {
            [una] => {
                let f = fuentes.remove(&k).unwrap();
                fuentes.insert(una.clone(), f);
            }
            [] => bail!("Falta {k} en la carpeta."),
            _ => bail!("Hay más de un archivo para {k}. Deja solo el nuevo: {son:?}"),
        }
    }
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

/// Huella con la que CurseForge reconoce archivos: murmur2 sin espacios.
fn huella_curse(datos: &[u8]) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let d: Vec<u8> = datos.iter().copied().filter(|b| !matches!(b, 9 | 10 | 13 | 32)).collect();
    let mut h = 1 ^ d.len() as u32;
    let mut trozos = d.chunks_exact(4);
    for c in &mut trozos {
        let mut k = u32::from_le_bytes(c.try_into().unwrap()).wrapping_mul(M);
        k = (k ^ (k >> 24)).wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    let r = trozos.remainder();
    if !r.is_empty() {
        for (i, b) in r.iter().enumerate() {
            h ^= (*b as u32) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h = (h ^ (h >> 13)).wrapping_mul(M);
    h ^ (h >> 15)
}

/// Pregunta a CurseForge por los archivos exactos. La clave solo se usa aquí,
/// al publicar: nunca llega al launcher. Si el autor bloqueó su mod para otros
/// programas no hay descarga directa y se devuelve su página.
fn busca_curseforge(rutas: &[String], juego: &Path) -> Result<HashMap<String, Origen>> {
    #[derive(Deserialize)]
    struct R<T> {
        data: T,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Iguales {
        exact_matches: Vec<Igual>,
    }
    #[derive(Deserialize)]
    struct Igual {
        file: Fichero,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fichero {
        id: u64,
        mod_id: u64,
        download_url: Option<String>,
        file_fingerprint: u32,
    }
    #[derive(Deserialize)]
    struct Mod {
        id: u64,
        links: Enlaces,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Enlaces {
        website_url: String,
    }
    let clave = std::env::var("CURSEFORGE_API_KEY").unwrap_or_default();
    let mut v = HashMap::new();
    if rutas.is_empty() {
        return Ok(v);
    }
    if clave.trim().is_empty() {
        println!("Sin CURSEFORGE_API_KEY: no busco en CurseForge.");
        return Ok(v);
    }
    let api = std::env::var("ZAZA_CURSEFORGE").unwrap_or("https://api.curseforge.com".into());
    let pide = |ruta: &str, cuerpo: serde_json::Value| {
        ureq::post(format!("{api}{ruta}"))
            .header("x-api-key", clave.trim())
            .send_json(cuerpo)
            .context("CurseForge no aceptó la consulta. Revisa CURSEFORGE_API_KEY")
    };
    let mut por_huella = HashMap::new();
    for r in rutas {
        por_huella.insert(huella_curse(&fs::read(juego.join(r))?), r);
    }
    let huellas: Vec<&u32> = por_huella.keys().collect();
    let r: R<Iguales> = pide("/v1/fingerprints/432", serde_json::json!({ "fingerprints": huellas }))?
        .body_mut()
        .read_json()?;
    let mut bloqueados = vec![];
    for Igual { file: f } in r.data.exact_matches {
        let Some(ruta) = por_huella.get(&f.file_fingerprint) else { continue };
        match f.download_url {
            Some(u) => {
                v.insert(ruta.to_string(), Origen::Url(u.replace(' ', "%20")));
            }
            None => bloqueados.push((f.mod_id, f.id, ruta.to_string())),
        }
    }
    bloqueados.retain(|b| !v.contains_key(&b.2));
    if !bloqueados.is_empty() {
        let ids: Vec<u64> = bloqueados.iter().map(|b| b.0).collect();
        let r: R<Vec<Mod>> =
            pide("/v1/mods", serde_json::json!({ "modIds": ids }))?.body_mut().read_json()?;
        let paginas: HashMap<u64, String> =
            r.data.into_iter().map(|m| (m.id, m.links.website_url)).collect();
        for (m, f, ruta) in bloqueados {
            if let Some(p) = paginas.get(&m) {
                v.insert(ruta, Origen::Pagina(format!("{p}/files/{f}")));
            }
        }
    }
    Ok(v)
}

#[cfg(test)]
mod pruebas {
    /// Prepara la prueba de publicar.ps1: la lista real, con la clave de prueba.
    #[test]
    #[ignore]
    fn vuelve_a_firmar() {
        use super::*;
        let casa = PathBuf::from(std::env::var("ZAZA_CASA").unwrap());
        let s: Sobre = serde_json::from_slice(&fs::read(std::env::var("ZAZA_REAL").unwrap()).unwrap()).unwrap();
        let mut datos = s.datos;
        // Para probar que el launcher se cambia solo, con un servidor local.
        if let Ok(exe) = std::env::var("ZAZA_LAUNCHER") {
            let mut m = Manifiesto::lee(datos.as_bytes()).unwrap();
            let exe = Path::new(&exe);
            m.launcher = Some(Propio {
                version: "99.0.0".into(),
                remoto: Remoto { url: "http://127.0.0.1:8123/nuevo.exe".into(), sha256: huella(exe).unwrap(), tamano: fs::metadata(exe).unwrap().len() },
            });
            datos = serde_json::to_string(&m).unwrap();
        }
        let firma = firma::firma(&fs::read_to_string(casa.join(CLAVE)).unwrap(), datos.as_bytes()).unwrap();
        fs::write(casa.join("lista.json"), serde_json::to_vec(&Sobre { datos, firma }).unwrap()).unwrap();
    }

    #[test]
    fn un_mod_del_servidor_lo_es_en_cualquier_version() {
        use super::mismo_mod;
        assert!(mismo_mod("mods/jefes-1.0.0.jar", "mods/jefes-1.0.2.jar"));
        assert!(mismo_mod("mods/jefes-1.0.0.jar", "mods/Jefes-2.0-beta.jar"));
        assert!(!mismo_mod("mods/jefes-1.0.0.jar", "mods/jefes-extra-1.0.0.jar"));
        assert!(!mismo_mod("mods/vetas-1.0.0.jar", "config/vetas-1.0.0.jar"));
    }

    #[test]
    fn comodin_acepta_una_sola_version() {
        use super::*;
        let f = || BTreeMap::from([("mods/doki-*.jar".to_string(), Fuente::Propio)]);
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut m = f();
        abre_comodines(&mut m, &r(&["mods/a.jar", "mods/doki-1.6.0.jar", "mods/viejos/doki-1.4.0.jar"])).unwrap();
        assert!(m.len() == 1 && m.contains_key("mods/doki-1.6.0.jar"));
        assert!(abre_comodines(&mut f(), &r(&["mods/a.jar"])).is_err());
        assert!(abre_comodines(&mut f(), &r(&["mods/doki-1.5.0.jar", "mods/doki-1.6.0.jar"])).is_err());
    }

    #[test]
    fn huella_como_la_de_curseforge() {
        // Valores de murmur2 con semilla 1, calculados aparte.
        for (t, h) in [("", 1540447798u32), ("hola", 562513149), ("hola mundo\n", 1911212772), ("a b\tc\r\nd e", 3469237630)] {
            assert_eq!(super::huella_curse(t.as_bytes()), h, "{t:?}");
        }
    }
}
