//! Cuando Minecraft se cierra por un error: encuentra el reporte que dejó, lo
//! explica en palabras simples y dice qué arreglo tiene.

use crate::{
    ajustes::{memoria_total_gb, recomendada, tope, Ajustes},
    equipo::{Equipo, Nivel},
    escribe_seguro, graficos,
    manifiesto::{revisa_ruta, Manifiesto},
    Rutas,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clase {
    Memoria,
    Ram,
    Video,
    Programa,
    Disco,
    Config,
    Ajenos,
    Mods,
    Shaders,
    Mundo,
    NoAbrio,
    Otro,
    Nada,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Arreglo {
    Reparar,
    Memoria(u32),
    Ligero,
    SinShaders,
    /// Mods que no son de la lista, dentro de `mods`.
    Apartar(Vec<String>),
    /// Un archivo dañado dentro de `config`.
    Config(String),
    Pagina(&'static str),
}

impl Arreglo {
    pub fn boton(&self) -> String {
        match self {
            Self::Reparar => "Reparar archivos".into(),
            Self::Memoria(g) => format!("Usar {g} GB"),
            Self::Ligero => "Poner gráficos ligeros".into(),
            Self::SinShaders => "Apagar los shaders".into(),
            Self::Apartar(m) if m.len() == 1 => "Apartar ese mod".into(),
            Self::Apartar(_) => "Apartar esos mods".into(),
            Self::Config(_) => "Arreglar configuración".into(),
            Self::Pagina(_) => "Abrir página del driver".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Fallo {
    pub clase: Clase,
    pub titulo: String,
    pub texto: String,
    pub arreglo: Option<Arreglo>,
    archivo: Option<PathBuf>,
}

/// Lo que hace falta para explicar un error.
pub struct Contexto<'a> {
    pub rutas: &'a Rutas,
    pub ajustes: &'a Ajustes,
    pub equipo: &'a Equipo,
    pub lista: Option<&'a Manifiesto>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Nota {
    /// Los errores hasta este momento ya se vieron.
    visto: u64,
    /// El último que se quiso arreglar, para no ofrecer lo mismo dos veces.
    arreglado: Option<Clase>,
}

fn nota(r: &Rutas) -> PathBuf {
    r.base.join("fallos.json")
}

fn lee_nota(r: &Rutas) -> Option<Nota> {
    serde_json::from_slice(&fs::read(nota(r)).ok()?).ok()
}

fn segundos(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Ya se enseñó: no se vuelve a avisar.
pub fn visto(r: &Rutas) -> Result<()> {
    let n = Nota { visto: segundos(SystemTime::now()), ..lee_nota(r).unwrap_or_default() };
    escribe_seguro(&nota(r), &serde_json::to_vec(&n)?)
}

fn recientes(d: PathBuf, sirve: impl Fn(&str) -> bool) -> Option<(SystemTime, PathBuf)> {
    fs::read_dir(d)
        .ok()?
        .flatten()
        .filter(|e| sirve(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max()
}

/// El final del archivo: ahí está lo que pasó, y así uno enorme no pesa.
fn cola(p: &Path, bytes: u64) -> String {
    let lee = || -> std::io::Result<Vec<u8>> {
        let mut f = fs::File::open(p)?;
        let n = f.metadata()?.len();
        f.seek(SeekFrom::Start(n.saturating_sub(bytes)))?;
        let mut v = vec![];
        f.take(bytes).read_to_end(&mut v)?;
        Ok(v)
    };
    String::from_utf8_lossy(&lee().unwrap_or_default()).into_owned()
}

fn cabeza(p: &Path, bytes: u64) -> String {
    let mut v = vec![];
    if let Ok(f) = fs::File::open(p) {
        let _ = f.take(bytes).read_to_end(&mut v);
    }
    String::from_utf8_lossy(&v).into_owned()
}

const SIN_MEMORIA: &str = "java.lang.OutOfMemoryError";

/// El error de la última partida, si terminó en uno.
fn ultimo(r: &Rutas) -> Option<(SystemTime, PathBuf)> {
    let j = r.juego();
    let registro = j.join("logs/latest.log");
    let fin = cola(&registro, 2 << 20);
    let reporte = recientes(j.join("crash-reports"), |n| n.starts_with("crash-") && n.ends_with(".txt"));
    let java = recientes(j.clone(), |n| n.starts_with("hs_err_pid") && n.ends_with(".log"))
        // Algunos drivers truenan al salir, cuando ya no importa.
        .filter(|_| !fin.contains(": Stopping!"));
    // Minecraft a veces aguanta quedarse sin memoria y solo lo apunta aquí.
    let memoria = fin
        .contains(SIN_MEMORIA)
        .then(|| Some((fs::metadata(&registro).ok()?.modified().ok()?, registro.clone())))
        .flatten();
    let (cuando, archivo) = reporte.into_iter().chain(java).max().or(memoria)?;
    // Al abrir el juego se guarda el registro anterior: después de este error
    // hubo otra partida, y esa terminó bien.
    let despues = recientes(j.join("logs"), |n| n.ends_with(".log.gz") && !n.starts_with("debug"));
    if archivo != registro && despues.is_some_and(|d| d.0 > cuando + Duration::from_secs(5)) {
        return None;
    }
    Some((cuando, archivo))
}

/// Un error que todavía no se ha enseñado.
pub fn nuevo(c: &Contexto) -> Option<Fallo> {
    let Some(n) = lee_nota(c.rutas) else {
        // La primera vez no se avisa de errores viejos.
        let _ = visto(c.rutas);
        return None;
    };
    let (cuando, archivo) = ultimo(c.rutas)?;
    (segundos(cuando) > n.visto).then(|| explica(c, Some(archivo), n.arreglado))
}

/// Para el botón "Algo falló" de Ajustes: el último, aunque ya se haya visto.
pub fn revisa(c: &Contexto) -> Fallo {
    match ultimo(c.rutas) {
        Some((_, a)) => explica(c, Some(a), lee_nota(c.rutas).and_then(|n| n.arreglado)),
        None => Fallo {
            clase: Clase::Nada,
            titulo: "No encontré ningún error".into(),
            texto: "La última partida terminó bien. Si algo no funciona, repara los archivos: se revisan todos y se bajan los que estén mal.".into(),
            arreglo: Some(Arreglo::Reparar),
            archivo: None,
        },
    }
}

/// El juego se cerró antes de enseñar su ventana y sin dejar ningún reporte.
pub fn no_abrio(c: &Contexto) -> Fallo {
    let r = recomendada(memoria_total_gb());
    let mucha = c.ajustes.memoria_gb > r;
    termina(
        Fallo {
            clase: Clase::NoAbrio,
            titulo: "Minecraft no llegó a abrir".into(),
            texto: if mucha {
                format!("Casi siempre pasa porque pide más memoria de la que hay libre. Para tu PC se recomiendan {r} GB.")
            } else {
                "Puede faltar memoria libre o haber un archivo dañado. Cierra el navegador y otros juegos, y repara los archivos.".into()
            },
            arreglo: Some(if mucha { Arreglo::Memoria(r) } else { Arreglo::Reparar }),
            archivo: None,
        },
        lee_nota(c.rutas).and_then(|n| n.arreglado),
    )
}

fn termina(mut f: Fallo, arreglado: Option<Clase>) -> Fallo {
    if arreglado == Some(f.clase) && f.arreglo.is_some() {
        f.texto += " Ya probaste este arreglo y volvió a pasar: mejor manda el reporte.";
    }
    f
}

fn explica(c: &Contexto, archivo: Option<PathBuf>, arreglado: Option<Clase>) -> Fallo {
    let a = archivo.as_deref().unwrap_or(Path::new(""));
    let de_java = a.file_name().is_some_and(|n| n.to_string_lossy().starts_with("hs_err"));
    let de_registro = a.ends_with("latest.log");
    let texto = if de_registro { SIN_MEMORIA.into() } else { cabeza(a, 1 << 20) };
    let (clase, titulo, texto, arreglo) = if de_java { por_java(c, &texto) } else { por_reporte(c, &texto) };
    termina(Fallo { clase, titulo: titulo.into(), texto, arreglo, archivo }, arreglado)
}

type Que = (Clase, &'static str, String, Option<Arreglo>);

/// Cuando lo que truena es Java mismo, por algo de fuera del juego.
fn por_java(c: &Contexto, t: &str) -> Que {
    if t.contains("insufficient memory") || t.contains("Out of Memory Error") {
        let (r, a) = (recomendada(memoria_total_gb()), c.ajustes);
        let arreglo = if a.memoria_gb > r {
            Some(Arreglo::Memoria(r))
        } else {
            (a.graficos != Nivel::Ligero).then_some(Arreglo::Ligero)
        };
        return (
            Clase::Ram,
            "Tu PC se quedó sin memoria",
            "No quedó memoria libre para Minecraft. Antes de jugar, cierra el navegador, Discord y otros juegos.".into(),
            arreglo,
        );
    }
    // "# C  [nvoglv64.dll+0x123]"
    let culpable = t
        .lines()
        .skip_while(|l| !l.contains("Problematic frame"))
        .nth(1)
        .and_then(|l| l.split('[').nth(1))
        .and_then(|l| l.split(['+', ']']).next())
        .unwrap_or("")
        .to_lowercase();
    let es = |v: &[&str]| v.iter().any(|x| culpable.starts_with(x));
    if es(&["nvoglv", "nvgpucomp", "nvwgf"]) {
        return video("NVIDIA");
    }
    if es(&["atio", "atig", "amdvlk", "amdxx", "amdxc"]) {
        return video("AMD");
    }
    if es(&["ig4", "ig7", "ig8", "ig9", "igc", "igd", "igxe"]) {
        return video("Intel");
    }
    if es(&["opengl32", "glfw", "lwjgl"]) {
        return video(&marca(c.equipo));
    }
    for (p, n) in [("rtss", "MSI Afterburner o RivaTuner"), ("nahimic", "Nahimic"), ("discordhook", "Discord"), ("gameoverlay", "Steam"), ("obs", "OBS"), ("bdcam", "Bandicam")] {
        if culpable.starts_with(p) {
            return (
                Clase::Programa,
                "Otro programa cerró Minecraft",
                format!("Fue {n}, que se mete en los juegos para mostrar cosas encima. Ciérralo o quítale esa opción y vuelve a jugar."),
                None,
            );
        }
    }
    (
        Clase::Otro,
        "Java se cerró de golpe",
        "No reconozco este error. Reinicia la PC y prueba otra vez. Si vuelve a pasar, manda el reporte.".into(),
        None,
    )
}

fn marca(e: &Equipo) -> String {
    let n = e.tarjeta.as_ref().map(|t| t.nombre.to_lowercase()).unwrap_or_default();
    match () {
        _ if n.contains("nvidia") || n.contains("geforce") => "NVIDIA",
        _ if n.contains("amd") || n.contains("radeon") => "AMD",
        _ if n.contains("intel") => "Intel",
        _ => "",
    }
    .into()
}

fn video(marca: &str) -> Que {
    let pagina = match marca {
        "NVIDIA" => Some("https://www.nvidia.com/Download/index.aspx"),
        "AMD" => Some("https://www.amd.com/en/support"),
        "Intel" => Some("https://www.intel.com/content/www/us/en/support/detect.html"),
        _ => None,
    };
    let de = if marca.is_empty() { String::new() } else { format!(" de {marca}") };
    (
        Clase::Video,
        "Falló el driver de video",
        format!("Es el programa que maneja tu tarjeta{de}. Instala el más nuevo, reinicia la PC y vuelve a jugar."),
        pagina.map(Arreglo::Pagina),
    )
}

fn por_reporte(c: &Contexto, t: &str) -> Que {
    let hay = |v: &[&str]| v.iter().any(|x| t.contains(x));
    if hay(&[SIN_MEMORIA]) {
        return memoria(c);
    }
    if hay(&["not enough space on the disk", "Espacio en disco insuficiente", "No space left on device"]) {
        return (
            Clase::Disco,
            "El disco está lleno",
            "Minecraft no pudo guardar. Borra cosas que no uses, deja unos 5 GB libres y vuelve a jugar.".into(),
            None,
        );
    }
    if hay(&["GLFW error 65542", "GLFW error 65543", "does not appear to support OpenGL", "Pixel format not accelerated"]) {
        return video(&marca(c.equipo));
    }
    // "Failed loading config file algo.toml of type CLIENT for modid algo"
    if let Some(n) = t.split("Failed loading config file ").nth(1).and_then(|x| x.split(" of type").next()) {
        let n = n.trim().replace('\\', "/");
        if revisa_ruta(&format!("config/{n}")).is_ok() && c.rutas.juego().join("config").join(&n).is_file() {
            return (
                Clase::Config,
                "Se dañó una configuración",
                format!("El archivo {n} quedó mal, casi siempre por un apagón. Se aparta y el juego hace uno nuevo."),
                Some(Arreglo::Config(n)),
            );
        }
    }
    let carga = hay(&["Mod loading error has occurred", "Mod Loading has failed"]);
    let ajenos = ajenos(c);
    if !ajenos.is_empty() {
        let bajo = t.to_lowercase();
        let nombrado: Vec<String> = ajenos
            .iter()
            .filter(|a| {
                let a = a.to_lowercase();
                bajo.contains(&a) || a.contains("optifine") && bajo.contains("optifine")
            })
            .cloned()
            .collect();
        // Un reporte nombra todos los mods; los de afuera son los primeros sospechosos.
        let v = if nombrado.is_empty() || !carga { ajenos } else { nombrado };
        let cuales = match v.len() {
            1..=3 => v.join(", "),
            n => format!("{}, {} y {} más", v[0], v[1], n - 2),
        };
        return (
            Clase::Ajenos,
            "Hay mods que no son de Bosses World",
            format!("Pueden chocar con los demás: {cuales}. Se guardan en la carpeta \"mods-apartados\", no se borran."),
            Some(Arreglo::Apartar(v)),
        );
    }
    let causa = t.split("A detailed walkthrough").next().unwrap_or(t);
    if ["ShaderCompileException", "net.irisshaders", "net.coderbot.iris"].iter().any(|x| causa.contains(x)) {
        return (
            Clase::Shaders,
            "Fallaron los shaders",
            "Tu tarjeta de video no pudo con los shaders. Se apagan y lo demás queda igual.".into(),
            Some(Arreglo::SinShaders),
        );
    }
    if carga || hay(&["ZipException", "zip END header", "is not a jar file", "is not a valid mod file"]) {
        return (
            Clase::Mods,
            "Un mod no pudo cargar",
            "Puede haber un archivo dañado o que falta. Se revisan todos y se bajan de nuevo los que estén mal.".into(),
            Some(Arreglo::Reparar),
        );
    }
    let mods = sospechosos(t);
    let parece = if mods.is_empty() { String::new() } else { format!(" Parece venir de {}.", mods.join(" o ")) };
    if hay(&["Description: Ticking", "Description: Exception ticking", "Description: Rendering entity", "Description: Rendering Block Entity"]) {
        return (
            Clase::Mundo,
            "Falló algo dentro del mundo",
            format!("Una criatura o un bloque cerró el juego.{parece} Vuelve a entrar. Si se cierra en el mismo lugar, manda el reporte."),
            None,
        );
    }
    (
        Clase::Otro,
        "Minecraft se cerró por un error",
        format!("No reconozco este error.{parece} Repara los archivos y prueba otra vez. Si vuelve a pasar, manda el reporte."),
        Some(Arreglo::Reparar),
    )
}

fn memoria(c: &Contexto) -> Que {
    let (total, a) = (memoria_total_gb(), c.ajustes);
    let (r, usa) = (recomendada(total), a.memoria_gb);
    let titulo = "A Minecraft se le acabó la memoria";
    let sube = if usa < r { r } else { (usa + 2).min(tope(total)) };
    if sube > usa && sube + 4 <= total {
        return (Clase::Memoria, titulo, format!("Tenía {usa} GB y no le alcanzaron. Tu PC puede darle {sube}."), Some(Arreglo::Memoria(sube)));
    }
    let ligero = a.graficos != Nivel::Ligero;
    let mas = if ligero { " Con gráficos ligeros gasta menos." } else { " Cierra otros programas y reinicia el juego cada par de horas." };
    (Clase::Memoria, titulo, format!("Tenía {usa} GB, que es lo que tu PC le puede dar.{mas}"), ligero.then_some(Arreglo::Ligero))
}

/// Mods que alguien puso a mano.
fn ajenos(c: &Contexto) -> Vec<String> {
    let Some(m) = c.lista else { return vec![] };
    let nuestros: HashSet<String> = m.archivos.iter().map(|a| a.ruta.to_lowercase()).collect();
    let mut v: Vec<String> = fs::read_dir(c.rutas.juego().join("mods"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().ends_with(".jar") && !nuestros.contains(&format!("mods/{}", n.to_lowercase())))
        .collect();
    v.sort();
    v
}

/// Forge apunta de qué mods sospecha: "\tNombre (id), Version: 1.0".
fn sospechosos(t: &str) -> Vec<String> {
    let mut l = t.lines().skip_while(|l| !l.starts_with("Suspected Mod"));
    let Some(primera) = l.next() else { return vec![] };
    let resto = primera.split_once(": ").map_or("", |x| x.1);
    std::iter::once(resto)
        .chain(l.take_while(|l| l.starts_with('\t') || l.trim().is_empty()))
        .filter_map(|l| {
            let (n, _) = l.split_once("), Version:")?;
            Some(n.rsplit_once(" (")?.0.trim().to_string())
        })
        .take(2)
        .collect()
}

/// Hace el arreglo. `Reparar`, `Memoria`, `Ligero` y `Pagina` son del launcher.
pub fn arregla(r: &Rutas, f: &Fallo) -> Result<()> {
    let j = r.juego();
    match &f.arreglo {
        Some(Arreglo::Apartar(v)) => {
            let d = j.join("mods-apartados");
            fs::create_dir_all(&d)?;
            for n in v {
                fs::rename(j.join("mods").join(n), d.join(n))
                    .with_context(|| format!("No pude apartar {n}. Espera a que Minecraft termine de cerrarse y prueba otra vez."))?;
            }
        }
        Some(Arreglo::Config(n)) => {
            let p = j.join("config").join(n);
            let mut roto = p.clone().into_os_string();
            roto.push(".roto");
            fs::rename(&p, roto).context("No pude apartar la configuración.")?;
        }
        Some(Arreglo::SinShaders) => graficos::apaga_shaders(r)?,
        _ => {}
    }
    let n = Nota { visto: segundos(SystemTime::now()), arreglado: Some(f.clase) };
    escribe_seguro(&nota(r), &serde_json::to_vec(&n)?)
}

/// Un solo archivo para mandar, sin nada personal.
pub fn reporte(c: &Contexto, f: &Fallo, launcher: &str) -> Result<PathBuf> {
    let j = c.rutas.juego();
    let mut t = format!(
        "Reporte de Zazalauncher {launcher}\n\n{}\n{}\n\n{}\nHilos: {}. Memoria: {} GB. Gráficos: {:?}.\nLista: {}\n",
        f.titulo,
        f.texto,
        c.equipo.describe(),
        c.equipo.hilos,
        c.ajustes.memoria_gb,
        c.ajustes.graficos,
        c.lista.map_or("no se pudo leer".into(), |m| format!("{} ({})", m.version, m.numero)),
    );
    let ajenos = ajenos(c);
    if !ajenos.is_empty() {
        t += &format!("Mods de afuera: {}\n", ajenos.join(", "));
    }
    let registro = j.join("logs/latest.log");
    if let Some(a) = f.archivo.as_ref().filter(|a| **a != registro) {
        let n = a.file_name().unwrap_or_default().to_string_lossy();
        let dentro = if n.starts_with("hs_err") {
            // Más abajo trae la orden con la que se abrió el juego y las
            // variables de Windows: ahí van la sesión y los nombres.
            cabeza(a, 1 << 20)
                .lines()
                .take_while(|l| !l.contains("S U M M A R Y") && !l.contains("P R O C E S S"))
                .filter(|l| !l.contains("Command Line") && !l.starts_with("Host:"))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            cabeza(a, 300 << 10)
        };
        t += &format!("\n===== {n} =====\n{dentro}\n");
    }
    t += &format!("\n===== latest.log =====\n{}\n", resume(&cabeza(&registro, 20 << 20)));
    let p = c.rutas.base.join("reporte").join("reporte-zazazines.txt");
    escribe_seguro(&p, limpia(&t, &secretos(c.rutas)).replace('\n', "\r\n").as_bytes())?;
    Ok(p)
}

/// El principio dice la tarjeta y los mods; el final, qué pasó. Los avisos que
/// se repiten salen tres veces y ya.
fn resume(t: &str) -> String {
    const PRINCIPIO: usize = 100 << 10;
    const FINAL: usize = 200 << 10;
    let mut veces: HashMap<&str, u32> = HashMap::new();
    let l: Vec<&str> = t
        .lines()
        .filter(|l| {
            // Sin la hora, para que se note que son iguales. Lo que no empieza
            // con hora es parte del error de arriba y se queda.
            let Some((_, que)) = l.strip_prefix('[').and_then(|x| x.split_once("] ")) else { return true };
            let n = veces.entry(que).or_default();
            *n += 1;
            *n <= 3
        })
        .collect();
    let mut n = 0;
    let a = l.iter().take_while(|l| { n += l.len() + 1; n <= PRINCIPIO }).count();
    n = 0;
    let z = l.len() - l[a..].iter().rev().take_while(|l| { n += l.len() + 1; n <= FINAL }).count();
    let corte = if z > a { format!("\n[... {} líneas menos ...]\n", z - a) } else { "\n".into() };
    l[..a].join("\n") + &corte + &l[z..].join("\n")
}

/// Nombres y direcciones que no deben salir de la PC.
fn secretos(r: &Rutas) -> Vec<String> {
    let mut v: Vec<String> = ["USERNAME", "USER", "COMPUTERNAME"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    v.extend(crate::casa().ok().and_then(|c| Some(c.file_name()?.to_string_lossy().into_owned())));
    let j = r.juego();
    // El registro dice el nombre al principio y la dirección al conectarse.
    for l in cabeza(&j.join("logs/latest.log"), 20 << 20).lines() {
        if let Some((_, n)) = l.split_once("Setting user: ") {
            v.push(n.trim().into());
        }
        if let Some((_, n)) = l.split_once("Connecting to ") {
            v.extend(n.split(',').next().map(|n| n.trim().to_string()));
        }
        for fin in [" joined the game", " left the game"] {
            if let Some(n) = l.strip_suffix(fin).and_then(|x| x.rsplit([' ', ']']).next()) {
                v.push(n.into());
            }
        }
    }
    if let Some(serde_json::Value::Array(a)) = fs::read(j.join("usercache.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        v.extend(a.iter().filter_map(|x| Some(x.get("name")?.as_str()?.to_string())));
    }
    // En servers.dat cada texto va como: 8, largo del nombre, nombre, largo, valor.
    let d = fs::read(j.join("servers.dat")).unwrap_or_default();
    for k in [&b"\x08\x00\x02ip"[..], &b"\x08\x00\x04name"[..]] {
        for i in d.windows(k.len()).enumerate().filter(|(_, w)| *w == k).map(|(i, _)| i + k.len()) {
            let Some(n) = d.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize) else { continue };
            let Some(t) = d.get(i + 2..i + 2 + n) else { continue };
            let t = String::from_utf8_lossy(t);
            v.push(t.rsplit_once(':').map_or(&*t, |x| x.0).to_string());
            v.push(t.into_owned());
        }
    }
    v.retain(|s| s.chars().count() >= 3 && !["minecraft", "forge", "java", "root"].contains(&s.to_lowercase().as_str()));
    v.sort_by_key(|s| std::cmp::Reverse(s.len()));
    v.dedup();
    v
}

const FUERA: [&str; 9] = [
    "[CHAT]", "Setting user", "Connecting to", "accessToken", "UUID of player", "joined the game", "left the game",
    "logged in with entity id", "lost connection",
];

fn limpia(t: &str, secretos: &[String]) -> String {
    let mut s = String::with_capacity(t.len());
    for l in t.lines().filter(|l| !FUERA.iter().any(|f| l.contains(f))) {
        let mut l = l.to_string();
        for x in secretos {
            l = cambia(&l, x);
        }
        for (a, z) in [("\\Users\\", '\\'), ("/Users/", '/'), ("/home/", '/'), ("Player['", '\'')] {
            l = tras(&l, a, z);
        }
        s += &l.split_inclusive([' ', '\t', '"', '\'', '(', ')', '[', ']', ',', '=', '/', '<', '>', ';']).map(ficha).collect::<String>();
        s.push('\n');
    }
    s
}

/// Cambia `x` por una marca, sin importar mayúsculas y solo palabra completa.
fn cambia(l: &str, x: &str) -> String {
    let (b, y) = (l.to_ascii_lowercase(), x.to_ascii_lowercase());
    let letra = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (mut s, mut i) = (String::new(), 0);
    while let Some(k) = b[i..].find(&y).map(|k| k + i) {
        let f = k + y.len();
        s += &l[i..k];
        s += if letra(l[..k].chars().next_back()) || letra(l[f..].chars().next()) { &l[k..f] } else { "<oculto>" };
        i = f;
    }
    s + &l[i..]
}

/// Oculta lo que va entre `a` y el siguiente `z`.
fn tras(l: &str, a: &str, z: char) -> String {
    let mut p = l.split(a);
    let mut s = p.next().unwrap_or("").to_string();
    for x in p {
        s += a;
        s += "<oculto>";
        s += x.find(z).map_or("", |i| &x[i..]);
    }
    s
}

/// Oculta direcciones, correos e identificadores de jugador.
fn ficha(p: &str) -> String {
    let n = p.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
    let sin_puerto = n.rsplit_once(':').map_or(n, |x| x.0);
    let ip = |s: &str| s.parse::<std::net::Ipv4Addr>().is_ok() || s.len() > 6 && s.parse::<std::net::Ipv6Addr>().is_ok();
    let correo = n.split_once('@').is_some_and(|(a, d)| {
        !a.is_empty() && d.contains('.') && d.starts_with(|c: char| c.is_alphabetic()) && !d.contains(['/', ':', '$'])
    });
    let h = n.trim_matches(|c: char| !c.is_ascii_hexdigit()).replace('-', "");
    let uuid = h.len() == 32 && h.chars().all(|c| c.is_ascii_hexdigit());
    if ip(n.trim_start_matches('/')) || ip(sin_puerto) || correo || uuid {
        format!("<oculto>{}", &p[n.len()..])
    } else {
        p.into()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::equipo::Tarjeta;

    struct Pc {
        _d: tempfile::TempDir,
        r: Rutas,
        a: Ajustes,
        e: Equipo,
        m: Manifiesto,
    }

    impl Pc {
        fn nueva() -> Self {
            let d = tempfile::tempdir().unwrap();
            let r = Rutas::nuevas(d.path());
            for x in ["logs", "crash-reports", "mods", "config"] {
                fs::create_dir_all(r.juego().join(x)).unwrap();
            }
            let m = serde_json::from_value(serde_json::json!({
                "formato": 1, "numero": 7, "version": "Bosses World 1", "minecraft": "1.20.1", "forge": "47.4.10",
                "instalador": {"url": "https://a.b/c", "sha256": "00", "tamano": 1},
                "java": {"url": "https://a.b/c", "sha256": "00", "tamano": 1},
                "novedades": [], "archivos": []
            }))
            .unwrap();
            let p = Self {
                _d: d,
                r,
                a: Ajustes { memoria_gb: 4, cerrar_al_jugar: true, graficos: Nivel::Equilibrado, directo: false },
                e: Equipo { ram_gb: 16, hilos: 8, tarjeta: Some(Tarjeta { nombre: "NVIDIA GeForce GTX 1650".into(), mb: None }) },
                m,
            };
            p.nota(0, None);
            p
        }
        fn nota(&self, visto: u64, arreglado: Option<Clase>) {
            escribe_seguro(&nota(&self.r), &serde_json::to_vec(&Nota { visto, arreglado }).unwrap()).unwrap();
        }
        fn pon(&self, a: &str, t: &str) {
            fs::write(self.r.juego().join(a), t).unwrap();
        }
        fn c(&self) -> Contexto<'_> {
            Contexto { rutas: &self.r, ajustes: &self.a, equipo: &self.e, lista: Some(&self.m) }
        }
        fn truena(&self, t: &str) -> Fallo {
            self.pon("crash-reports/crash-2026-12-27_10.00.00-client.txt", t);
            nuevo(&self.c()).unwrap()
        }
    }

    fn java(l: &str) -> String {
        format!("#\n# A fatal error has been detected\n#\n# Problematic frame:\n# C  [{l}+0x1234]\n#\n")
    }

    #[test]
    fn avisa_una_vez_y_solo_de_la_ultima_partida() {
        let p = Pc::nueva();
        assert!(nuevo(&p.c()).is_none());
        assert_eq!(revisa(&p.c()).clase, Clase::Nada);
        p.truena("Description: Unexpected error");
        visto(&p.r).unwrap();
        assert!(nuevo(&p.c()).is_none());
        assert_eq!(revisa(&p.c()).clase, Clase::Otro);

        // Después de ese error se jugó bien.
        p.nota(0, None);
        assert!(nuevo(&p.c()).is_some());
        p.pon("logs/2026-12-27-1.log.gz", "");
        let f = fs::File::options().write(true).open(p.r.juego().join("logs/2026-12-27-1.log.gz")).unwrap();
        f.set_modified(SystemTime::now() + Duration::from_secs(60)).unwrap();
        assert!(nuevo(&p.c()).is_none());

        // Quien estrena esto no recibe avisos de errores viejos.
        let q = Pc::nueva();
        fs::remove_file(nota(&q.r)).unwrap();
        q.pon("crash-reports/crash-1.txt", "x");
        assert!(nuevo(&q.c()).is_none() && nuevo(&q.c()).is_none());
    }

    #[test]
    fn el_driver_que_truena_al_salir_no_cuenta() {
        let p = Pc::nueva();
        p.pon("hs_err_pid12.log", &java("nvoglv64.dll"));
        assert_eq!(nuevo(&p.c()).unwrap().clase, Clase::Video);
        p.pon("logs/latest.log", "[10:00:00] [Render thread/INFO] [minecraft/Minecraft]: Stopping!\n");
        assert!(nuevo(&p.c()).is_none());
    }

    #[test]
    fn reconoce_los_errores_comunes() {
        for (l, c) in [
            ("atio6axx.dll", Clase::Video),
            ("ig9icd64.dll", Clase::Video),
            ("RTSSHooks64.dll", Clase::Programa),
            ("ntdll.dll", Clase::Otro),
        ] {
            let p = Pc::nueva();
            p.pon("hs_err_pid1.log", &java(l));
            assert_eq!(nuevo(&p.c()).unwrap().clase, c, "{l}");
        }
        let p = Pc::nueva();
        p.pon("hs_err_pid1.log", "# There is insufficient memory for the Java Runtime Environment to continue.");
        assert_eq!(nuevo(&p.c()).unwrap().clase, Clase::Ram);

        for (t, c, a) in [
            ("java.io.IOException: There is not enough space on the disk", Clase::Disco, None),
            ("GLFW error 65542: WGL: The driver does not appear to support OpenGL", Clase::Video, Some("Abrir página del driver")),
            ("Description: Mod loading error has occurred\nFile x.jar is not a jar file", Clase::Mods, Some("Reparar archivos")),
            ("net.irisshaders.iris.gl.shader.ShaderCompileException: x\nA detailed walkthrough", Clase::Shaders, Some("Apagar los shaders")),
            ("Description: Rendering screen\nA detailed walkthrough\nnet.irisshaders.x", Clase::Otro, Some("Reparar archivos")),
        ] {
            let f = Pc::nueva().truena(t);
            assert_eq!((f.clase, f.arreglo.map(|a| a.boton()).as_deref()), (c, a), "{t}");
        }
        let f = Pc::nueva().truena("Description: Ticking entity\nSuspected Mods: \n\tL_Ender's Cataclysm (cataclysm), Version: 3.1\n\t\tat x\n\n\tDoki (doki), Version: 1\n\nStacktrace:");
        assert_eq!(f.clase, Clase::Mundo);
        assert!(f.texto.contains("L_Ender's Cataclysm o Doki."), "{}", f.texto);
        assert_eq!(sospechosos("Suspected Mods: NONE\nStacktrace:"), Vec::<String>::new());
    }

    #[test]
    fn sin_memoria_aunque_no_haya_reporte() {
        let p = Pc::nueva();
        p.pon("logs/latest.log", "[x] Out of memory\njava.lang.OutOfMemoryError: Java heap space\n[x]: Stopping!\n");
        assert_eq!(nuevo(&p.c()).unwrap().clase, Clase::Memoria);
        assert_eq!(no_abrio(&p.c()).arreglo, Some(Arreglo::Reparar));
    }

    #[test]
    fn aparta_lo_de_afuera_y_no_insiste() {
        let p = Pc::nueva();
        p.pon("mods/OptiFine_1.20.1.jar", "x");
        let f = p.truena("Description: Mod loading error has occurred\noptifine");
        assert_eq!(f.arreglo, Some(Arreglo::Apartar(vec!["OptiFine_1.20.1.jar".into()])));
        arregla(&p.r, &f).unwrap();
        assert!(p.r.juego().join("mods-apartados/OptiFine_1.20.1.jar").exists() && !p.r.juego().join("mods/OptiFine_1.20.1.jar").exists());
        assert!(nuevo(&p.c()).is_none());

        p.pon("config/a.toml", "\0\0");
        p.nota(0, Some(Clase::Config));
        let f = p.truena("ConfigLoadingException: Failed loading config file a.toml of type CLIENT for modid a");
        assert!(f.texto.contains("Ya probaste"));
        arregla(&p.r, &f).unwrap();
        assert!(p.r.juego().join("config/a.toml.roto").exists());
        p.nota(0, None);
        let f = p.truena("Failed loading config file ../../options.txt of type CLIENT");
        assert_eq!(f.clase, Clase::Otro);
    }

    #[test]
    fn el_registro_se_resume_sin_perder_el_error() {
        let mut t = String::from("[10:00] [main/INFO]: Tarjeta X\n");
        for i in 0..500 {
            t += &format!("[10:{i}] [main/WARN]: siempre igual\n");
        }
        assert_eq!(resume(&t).matches("siempre igual").count(), 3);
        for i in 0..9000 {
            t += &format!("[11:{i}] [main/INFO]: cosa número {i} con algo de texto\n");
        }
        t += "[12:00] [main/ERROR]: tronó\n\tat a.b(C.java:1)\n\tat a.b(C.java:1)\n";
        let r = resume(&t);
        assert!(r.len() < 310 << 10 && r.contains("Tarjeta X") && r.contains("líneas menos"));
        assert!(r.ends_with("tronó\n\tat a.b(C.java:1)\n\tat a.b(C.java:1)"));
        assert_eq!(resume(""), "\n");
    }

    #[test]
    fn el_reporte_no_lleva_nada_personal() {
        let p = Pc::nueva();
        p.pon("usercache.json", r#"[{"name":"AmigoDos","uuid":"x"}]"#);
        let mut d = b"\x0a\x00\x00\x09\x00\x07servers\x0a\x00\x00\x00\x01\x08\x00\x02ip\x00\x16".to_vec();
        d.extend(b"play.secreto.net:25577\x08\x00\x04name\x00\x08MiServer\x00\x00");
        fs::write(p.r.juego().join("servers.dat"), &d).unwrap();
        p.pon("logs/latest.log", concat!(
            "[10:00:00] [main/INFO]: Setting user: RatonUno\n",
            "[10:00:01] [Render thread/INFO]: Connecting to otro.sitio.org, 25565\n",
            "[10:00:02] [Render thread/INFO]: [System] [CHAT] <Fulano> mi clave es 1234\n",
            "[10:00:03] ratonuno perdió en play.secreto.net:25577 y otro.sitio.org\n",
            "[10:00:04] C:\\Users\\Juan Perez\\AppData y 203.0.113.7:25565 (/198.51.100.4:5000) 2001:db8::1\n",
            "[10:00:05] ServerPlayer['Zutano'/12] 01234567-89ab-cdef-0123-456789abcdef a.b@correo.com AmigoDos MiServer\n",
            "[10:00:06] TRANSFORMER/minecraft@1.20.1/net.minecraft.Main forge 47.4.10 Objeto@1a2b3c RatonUnoMod\n",
        ));
        let f = p.truena("Description: Unexpected error\n\tat cosa.importante(X.java:10)");
        let t = fs::read_to_string(reporte(&p.c(), &f, "9.9.9").unwrap()).unwrap();
        for x in ["RatonUno ", "ratonuno ", "secreto", "sitio.org", "Fulano", "1234 ", "clave", "Juan", "203.0", "198.51", "2001:db8", "Zutano", "456789abcdef", "correo", "AmigoDos", "MiServer", "25577"] {
            assert!(!t.contains(x), "quedó {x}\n{t}");
        }
        for x in ["cosa.importante(X.java:10)", "[10:00:03]", "minecraft@1.20.1/net.minecraft.Main", "47.4.10", "Objeto@1a2b3c", "RatonUnoMod", "9.9.9", "GTX 1650"] {
            assert!(t.contains(x), "falta {x}\n{t}");
        }

        let g = Pc::nueva();
        g.pon("hs_err_pid1.log", &(java("ntdll.dll") + "Command Line: --accessToken abc\n---------------  P R O C E S S  ------\nUSERNAME=Mengano\n"));
        let f = nuevo(&g.c()).unwrap();
        let t = fs::read_to_string(reporte(&g.c(), &f, "1").unwrap()).unwrap();
        assert!(t.contains("ntdll.dll") && !t.contains("Mengano") && !t.contains("abc"), "{t}");
    }
}
