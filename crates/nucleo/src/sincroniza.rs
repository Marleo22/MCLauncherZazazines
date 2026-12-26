//! Deja la carpeta del juego igual a la lista: baja solo lo que cambió, quita
//! solo lo que el launcher puso antes y, si algo falla, vuelve a como estaba.

use crate::descarga::{huella, Red};
use crate::manifiesto::{Archivo, Manifiesto, Origen};
use crate::{escribe_seguro, Rutas};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Estado {
    pub numero: u64,
    pub version: String,
    pub archivos: BTreeMap<String, Puesto>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Puesto {
    pub sha256: String,
    pub tamano: u64,
    /// Fecha del archivo al ponerlo: si no cambió, no hace falta releerlo.
    pub fecha: u128,
}

impl Estado {
    pub fn lee(r: &Rutas) -> Self {
        fs::read(r.estado()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }
}

#[derive(Debug, Default)]
pub struct Plan {
    pub traer: Vec<Archivo>,
    pub quitar: Vec<String>,
}

impl Plan {
    pub fn vacio(&self) -> bool {
        self.traer.is_empty() && self.quitar.is_empty()
    }
    pub fn bytes(&self) -> u64 {
        self.traer.iter().map(|a| a.tamano).sum()
    }
}

fn fecha(p: &Path) -> Option<u128> {
    fs::metadata(p).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_nanos())
}

/// `profundo` relee todos los archivos: es lo que usa "Reparar".
pub fn planea(m: &Manifiesto, r: &Rutas, profundo: bool) -> Result<Plan> {
    let e = Estado::lee(r);
    if m.numero < e.numero {
        bail!("La lista de actualizaciones es más vieja que la que ya tienes. No la instalé.");
    }
    let mut p = Plan::default();
    for a in &m.archivos {
        let donde = r.juego().join(&a.ruta);
        let bien = match fs::metadata(&donde) {
            Err(_) => false,
            Ok(_) if a.solo_si_falta => true,
            Ok(d) if !d.is_file() || d.len() != a.tamano => false,
            Ok(_) => {
                let conocido = !profundo
                    && e.archivos.get(&a.ruta).is_some_and(|x| {
                        x.sha256 == a.sha256 && Some(x.fecha) == fecha(&donde)
                    });
                conocido || huella(&donde)? == a.sha256
            }
        };
        if !bien {
            p.traer.push(a.clone());
        }
    }
    let nuevas: HashSet<String> = m.archivos.iter().map(|a| a.ruta.to_lowercase()).collect();
    p.quitar = e
        .archivos
        .keys()
        .filter(|k| !nuevas.contains(&k.to_lowercase()) && r.juego().join(k).exists())
        .cloned()
        .collect();
    Ok(p)
}

/// Dónde puede haber ya un mod: Descargas y las instancias de CurseForge.
pub fn carpetas_de_la_pc() -> Vec<PathBuf> {
    let Ok(casa) = crate::casa() else { return vec![] };
    let mut v = vec![casa.join("Downloads"), casa.join("Descargas")];
    // Windows deja mover Descargas a otro disco.
    if let Some(d) = dirs::download_dir().filter(|d| !v.contains(d)) {
        v.push(d);
    }
    for inst in ["curseforge/minecraft/Instances", "Documents/curseforge/minecraft/Instances"] {
        if let Ok(d) = fs::read_dir(casa.join(inst)) {
            v.extend(d.flatten().map(|x| x.path().join("mods")));
        }
    }
    v
}

fn por_tamano(carpetas: &[PathBuf]) -> HashMap<u64, Vec<PathBuf>> {
    let mut h: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for e in carpetas.iter().filter_map(|c| fs::read_dir(c).ok()).flatten().flatten() {
        if let Ok(m) = e.metadata() {
            if m.is_file() {
                h.entry(m.len()).or_default().push(e.path());
            }
        }
    }
    h
}

/// De los que se bajan a mano, cuáles todavía no están en la PC.
pub fn sin_llegar(faltan: &[Archivo], carpetas: &[PathBuf]) -> Vec<Archivo> {
    let locales = por_tamano(carpetas);
    let esta = |a: &&Archivo| {
        let mut c = locales.get(&a.tamano).into_iter().flatten();
        !c.any(|c| huella(c).is_ok_and(|h| h == a.sha256))
    };
    faltan.iter().filter(esta).cloned().collect()
}

/// La página de CurseForge que empieza la descarga sola.
pub fn pagina_que_baja(u: &str) -> String {
    match u.split_once("/files/") {
        Some((mod_, id))
            if mod_.starts_with("https://www.curseforge.com/")
                && !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_digit()) =>
        {
            format!("{mod_}/download/{id}")
        }
        _ => u.to_string(),
    }
}

/// Deja todo lo que falta en `descargas/`. Devuelve los que el jugador tiene
/// que bajar a mano; si hay alguno, no se debe aplicar todavía.
pub fn descarga(
    p: &Plan,
    r: &Rutas,
    red: &Red,
    carpetas: &[PathBuf],
    alto: &AtomicBool,
    avance: &(dyn Fn(i64) + Sync),
) -> Result<Vec<Archivo>> {
    let locales = por_tamano(carpetas);
    let mut vistos = HashSet::new();
    let cola: Vec<&Archivo> = p.traer.iter().filter(|a| vistos.insert(&a.sha256)).collect();
    // Los repetidos ya cuentan como hechos.
    avance(p.bytes() as i64 - cola.iter().map(|a| a.tamano as i64).sum::<i64>());
    let turno = AtomicUsize::new(0);
    let fallo: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let faltan = Mutex::new(vec![]);
    fs::create_dir_all(r.descargas())?;
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                while let Some(a) = cola.get(turno.fetch_add(1, Ordering::Relaxed)) {
                    if alto.load(Ordering::Relaxed) || fallo.lock().unwrap().is_some() {
                        return;
                    }
                    let res = (|| -> Result<bool> {
                        let listo = r.descargas().join(&a.sha256);
                        if listo.is_file() && huella(&listo)? == a.sha256 {
                            avance(a.tamano as i64);
                            return Ok(true);
                        }
                        for c in locales.get(&a.tamano).into_iter().flatten() {
                            if huella(c).is_ok_and(|h| h == a.sha256) {
                                let t = r.descargas().join(format!("{}.copia", a.sha256));
                                fs::copy(c, &t)?;
                                fs::rename(&t, &listo)?;
                                avance(a.tamano as i64);
                                return Ok(true);
                            }
                        }
                        match &a.origen {
                            Origen::Pagina(_) => Ok(false),
                            Origen::Url(u) => red
                                .baja(u, &a.sha256, a.tamano, &r.descargas(), alto, avance)
                                .with_context(|| format!("No pude bajar {}", a.ruta))
                                .map(|_| true),
                        }
                    })();
                    match res {
                        Ok(true) => {}
                        Ok(false) => faltan.lock().unwrap().push((*a).clone()),
                        Err(e) => {
                            fallo.lock().unwrap().get_or_insert(e);
                            return;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = fallo.into_inner().unwrap() {
        return Err(e);
    }
    if alto.load(Ordering::Relaxed) {
        bail!("Pausado.");
    }
    let mut f = faltan.into_inner().unwrap();
    f.sort_by(|a, b| a.ruta.cmp(&b.ruta));
    Ok(f)
}

/// Diario del cambio: si se va la luz a la mitad, dice cómo deshacerlo.
#[derive(Serialize, Deserialize)]
struct Paso {
    ruta: String,
    habia: bool,
    /// Vacía si el archivo solo se quita.
    sha256: String,
}

fn mueve(de: &Path, a: &Path) -> Result<()> {
    if let Some(p) = a.parent() {
        fs::create_dir_all(p)?;
    }
    fs::rename(de, a).with_context(|| {
        format!(
            "No pude cambiar {}. Cierra Minecraft y prueba otra vez.",
            a.file_name().unwrap_or_default().to_string_lossy()
        )
    })
}

fn limpia(d: &Path) -> Result<()> {
    if d.exists() {
        fs::remove_dir_all(d)?;
    }
    Ok(())
}

pub fn aplica(m: &Manifiesto, p: &Plan, r: &Rutas) -> Result<()> {
    recupera(r)?;
    limpia(&r.respaldo())?;
    let mut pasos: Vec<Paso> = vec![];
    for (ruta, sha) in p
        .quitar
        .iter()
        .map(|q| (q, ""))
        .chain(p.traer.iter().map(|a| (&a.ruta, a.sha256.as_str())))
    {
        // `quitar` sale de un archivo local: se revisa igual que lo remoto.
        crate::manifiesto::revisa_ruta(ruta)?;
        if !sha.is_empty() && !r.descargas().join(sha).is_file() {
            bail!("Falta descargar {ruta}.");
        }
        pasos.push(Paso {
            ruta: ruta.clone(),
            habia: r.juego().join(ruta).exists(),
            sha256: sha.into(),
        });
    }
    if !pasos.is_empty() {
        escribe_seguro(&r.cambio(), &serde_json::to_vec(&pasos)?)?;
    }
    if let Err(e) = cambia(&pasos, r) {
        recupera(r).context("No pude deshacer el cambio. Usa Reparar en Ajustes.")?;
        return Err(e);
    }

    let mut e =
        Estado { numero: m.numero, version: m.version.clone(), archivos: BTreeMap::new() };
    for a in m.archivos.iter().filter(|a| !a.solo_si_falta) {
        let f = fecha(&r.juego().join(&a.ruta)).unwrap_or(0);
        e.archivos.insert(
            a.ruta.clone(),
            Puesto { sha256: a.sha256.clone(), tamano: a.tamano, fecha: f },
        );
    }
    escribe_seguro(&r.estado(), &serde_json::to_vec_pretty(&e)?)?;
    if r.cambio().exists() {
        fs::remove_file(r.cambio())?;
    }
    // Si esto falla solo queda basura, que se limpia en la próxima.
    let _ = limpia(&r.respaldo());
    let _ = limpia(&r.descargas());
    Ok(())
}

fn cambia(pasos: &[Paso], r: &Rutas) -> Result<()> {
    let mut usos: HashMap<&str, usize> = HashMap::new();
    for p in pasos {
        *usos.entry(&p.sha256).or_default() += 1;
    }
    for p in pasos {
        let destino = r.juego().join(&p.ruta);
        if p.habia {
            mueve(&destino, &r.respaldo().join(&p.ruta))?;
        }
        if p.sha256.is_empty() {
            continue;
        }
        let de = r.descargas().join(&p.sha256);
        let u = usos.get_mut(p.sha256.as_str()).unwrap();
        *u -= 1;
        if *u == 0 {
            mueve(&de, &destino)?;
        } else {
            fs::create_dir_all(destino.parent().unwrap())?;
            fs::copy(&de, &destino)?;
        }
    }
    Ok(())
}

/// Si el cambio anterior quedó a medias, regresa todo a como estaba.
pub fn recupera(r: &Rutas) -> Result<()> {
    let Ok(d) = fs::read(r.cambio()) else { return Ok(()) };
    let pasos: Vec<Paso> = serde_json::from_slice(&d)?;
    for p in pasos.iter().rev() {
        crate::manifiesto::revisa_ruta(&p.ruta)?;
        let destino = r.juego().join(&p.ruta);
        let copia = r.respaldo().join(&p.ruta);
        // Con respaldo ausente y `habia`, este paso nunca empezó.
        if p.habia && !copia.exists() {
            continue;
        }
        if destino.exists() && !p.sha256.is_empty() {
            // Se guarda lo bajado para no descargarlo de nuevo.
            mueve(&destino, &r.descargas().join(&p.sha256))?;
        }
        if p.habia {
            mueve(&copia, &destino)?;
        }
    }
    fs::remove_file(r.cambio())?;
    Ok(())
}
