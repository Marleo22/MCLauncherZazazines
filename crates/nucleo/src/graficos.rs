//! Baja los gráficos según la PC. Solo quita: si el jugador ya tenía algo más
//! ligero, se queda. Guarda lo que había para poder regresarlo.

use crate::{equipo::Nivel, escribe_seguro, Rutas};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;

enum Meta {
    /// Un número más chico pesa menos.
    Hasta(f64),
    /// Un número más grande pesa menos.
    Desde(f64),
    /// De lo más ligero a lo más pesado, y hasta dónde se permite.
    Orden(&'static [&'static str], usize),
}
use Meta::*;

struct Cambio {
    archivo: &'static str,
    clave: &'static str,
    /// Lo que usa Minecraft si no está escrito. Vacío: solo se cambia si existe.
    normal: &'static str,
    ligero: Meta,
    equilibrado: Option<Meta>,
}

const OPCIONES: &str = "options.txt";
const NUBES: &[&str] = &["false", "\"fast\"", "\"true\""];
const SI_NO: &[&str] = &["false", "true"];
const LUCES: &[&str] = &["\"OFF\"", "\"SLOW\"", "\"FAST\"", "\"REALTIME\""];

fn cambios() -> Vec<Cambio> {
    let op = |clave, normal, ligero, equilibrado| Cambio { archivo: OPCIONES, clave, normal, ligero, equilibrado };
    vec![
        op("renderDistance", "12", Hasta(6.0), Some(Hasta(10.0))),
        op("simulationDistance", "12", Hasta(5.0), Some(Hasta(8.0))),
        op("entityDistanceScaling", "1.0", Hasta(0.75), None),
        op("graphicsMode", "1", Hasta(0.0), Some(Hasta(1.0))),
        op("renderClouds", "\"true\"", Orden(NUBES, 0), Some(Orden(NUBES, 1))),
        // No el mínimo: varios jefes avisan sus ataques con partículas.
        op("particles", "0", Desde(1.0), None),
        op("biomeBlendRadius", "2", Hasta(0.0), Some(Hasta(1.0))),
        op("entityShadows", "true", Orden(SI_NO, 0), None),
        op("maxFps", "120", Hasta(60.0), None),
        // Lo que más pesa: el modpack trae los shaders encendidos.
        Cambio { archivo: "config/oculus.properties", clave: "enableShaders", normal: "", ligero: Orden(SI_NO, 0), equilibrado: Some(Orden(SI_NO, 0)) },
        Cambio { archivo: "config/sodiumdynamiclights-client.toml", clave: "mode", normal: "", ligero: Orden(LUCES, 1), equilibrado: Some(Orden(LUCES, 2)) },
    ]
}

/// Versión de los datos de Minecraft 1.20.1. Sin ella toma el archivo por uno
/// viejísimo y lo convierte.
const VERSION: &str = "version:3465\n";

#[derive(Serialize, Deserialize)]
struct Puesto {
    archivo: String,
    clave: String,
    /// `None` si no estaba escrito.
    antes: Option<String>,
    ahora: String,
}

#[derive(Serialize, Deserialize)]
struct Hecho {
    nivel: Nivel,
    puesto: Vec<Puesto>,
}

/// Deja los gráficos en `nivel`. Se hace una vez: lo que el jugador cambie
/// después dentro del juego se respeta. Con el juego cerrado.
pub fn pon(r: &Rutas, nivel: Nivel) -> Result<bool> {
    let nota = r.base.join("graficos.json");
    let hecho: Option<Hecho> = fs::read(&nota).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if hecho.as_ref().map_or(nivel == Nivel::Completo, |h| h.nivel == nivel) {
        return Ok(false);
    }
    let mut nuevo = Hecho { nivel, puesto: vec![] };
    let mut archivos: Vec<(&str, Option<String>)> = vec![];
    for c in cambios() {
        if !archivos.iter().any(|a| a.0 == c.archivo) {
            archivos.push((c.archivo, lee(r, c.archivo)?));
        }
        let texto = &mut archivos.iter_mut().find(|a| a.0 == c.archivo).unwrap().1;
        // Primero se regresa lo que puso el nivel anterior, si nadie lo movió.
        let previo = hecho.iter().flat_map(|h| &h.puesto).find(|p| p.archivo == c.archivo && p.clave == c.clave);
        if let (Some(p), Some(t)) = (previo, texto.as_mut()) {
            if valor(t, c.clave).is_some_and(|v| iguales(v, &p.ahora)) {
                *t = escribe(t, &p.archivo, c.clave, p.antes.as_deref());
            }
        }
        let meta = match nivel {
            Nivel::Ligero => Some(c.ligero),
            Nivel::Equilibrado => c.equilibrado,
            Nivel::Completo => None,
        };
        let Some(meta) = meta else { continue };
        let antes = texto.as_ref().and_then(|t| valor(t, c.clave)).map(str::to_string);
        let actual = antes.as_deref().unwrap_or(c.normal);
        if actual.is_empty() {
            continue;
        }
        let Some(ahora) = baja(actual, &meta) else { continue };
        let t = texto.get_or_insert_with(|| VERSION.into());
        *t = escribe(t, c.archivo, c.clave, Some(&ahora));
        nuevo.puesto.push(Puesto { archivo: c.archivo.into(), clave: c.clave.into(), antes, ahora });
    }
    // La nota va antes: si se corta aquí, todavía se sabe qué había.
    escribe_seguro(&nota, &serde_json::to_vec_pretty(&nuevo)?)?;
    for (a, t) in archivos {
        let Some(t) = t else { continue };
        if lee(r, a)?.as_ref() != Some(&t) {
            escribe_seguro(&r.juego().join(a), &t.chars().map(|c| c as u8).collect::<Vec<_>>())?;
        }
    }
    Ok(true)
}

pub fn apaga_shaders(r: &Rutas) -> Result<()> {
    let a = "config/oculus.properties";
    let t = escribe(&lee(r, a)?.unwrap_or_default(), a, "enableShaders", Some("false"));
    escribe_seguro(&r.juego().join(a), &t.chars().map(|c| c as u8).collect::<Vec<_>>())
}

/// Un carácter por byte: así lo demás del archivo queda idéntico, sea cual sea
/// su codificación.
fn lee(r: &Rutas, archivo: &str) -> Result<Option<String>> {
    match fs::read(r.juego().join(archivo)) {
        Ok(b) => Ok(Some(b.into_iter().map(char::from).collect())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Dónde está el valor en un renglón `clave:v`, `clave=v` o `clave = v`.
fn lugar(texto: &str, clave: &str) -> Option<std::ops::Range<usize>> {
    let mut desde = 0;
    for l in texto.split_inclusive('\n') {
        let sangria = l.len() - l.trim_start().len();
        if let Some(resto) = l[sangria..].strip_prefix(clave) {
            let sin = resto.trim_start();
            if sin.starts_with([':', '=']) {
                let v = sin[1..].trim();
                let ini = desde + l.len() - sin[1..].trim_start().len();
                return Some(if v.is_empty() { let f = desde + l.trim_end().len(); f..f } else { ini..ini + v.len() });
            }
        }
        desde += l.len();
    }
    None
}

fn valor<'a>(texto: &'a str, clave: &str) -> Option<&'a str> {
    lugar(texto, clave).map(|l| &texto[l])
}

fn escribe(texto: &str, archivo: &str, clave: &str, nuevo: Option<&str>) -> String {
    match (lugar(texto, clave), nuevo) {
        (Some(l), Some(n)) => format!("{}{n}{}", &texto[..l.start], &texto[l.end..]),
        (Some(l), None) => {
            let a = texto[..l.start].rfind('\n').map_or(0, |i| i + 1);
            let z = texto[l.end..].find('\n').map_or(texto.len(), |i| l.end + i + 1);
            format!("{}{}", &texto[..a], &texto[z..])
        }
        (None, Some(n)) => {
            let salto = if texto.is_empty() || texto.ends_with('\n') { "" } else { "\n" };
            let signo = if archivo == OPCIONES { ':' } else { '=' };
            format!("{texto}{salto}{clave}{signo}{n}\n")
        }
        (None, None) => texto.into(),
    }
}

fn limpio(v: &str) -> &str {
    v.trim().trim_matches('"')
}

/// Minecraft puede reescribir `false` como `"false"`, o `6` como `6.0`.
fn iguales(a: &str, b: &str) -> bool {
    match (limpio(a).parse::<f64>(), limpio(b).parse::<f64>()) {
        (Ok(a), Ok(b)) => a == b,
        _ => limpio(a).eq_ignore_ascii_case(limpio(b)),
    }
}

/// El valor nuevo, o nada si ya es igual o más ligero.
fn baja(actual: &str, meta: &Meta) -> Option<String> {
    let n = limpio(actual).parse::<f64>();
    match meta {
        Hasta(m) => (n.ok()? > *m).then(|| m.to_string()),
        Desde(m) => (n.ok()? < *m).then(|| m.to_string()),
        Orden(v, tope) => (v.iter().position(|x| iguales(x, actual))? > *tope).then(|| v[*tope].to_string()),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    struct Pc(#[allow(dead_code)] tempfile::TempDir, Rutas);
    impl Pc {
        fn nueva() -> Self {
            let d = tempfile::tempdir().unwrap();
            let r = Rutas::nuevas(d.path());
            fs::create_dir_all(r.juego().join("config")).unwrap();
            Self(d, r)
        }
        fn pon(&self, a: &str, t: &[u8]) {
            fs::write(self.1.juego().join(a), t).unwrap();
        }
        fn ve(&self, a: &str) -> String {
            String::from_utf8_lossy(&fs::read(self.1.juego().join(a)).unwrap()).into()
        }
    }

    const OPS: &str = "version:3465\r\nrenderDistance:16\r\nsimulationDistance:4\r\nmaxFps:260\r\ngraphicsMode:2\r\nrenderClouds:\"true\"\r\nparticles:0\r\nentityShadows:true\r\nbiomeBlendRadius:2\r\nentityDistanceScaling:1.0\r\nkey_key.forward:key.keyboard.w\r\nlang:es_mx\r\n";
    const LUZ: &str = "[sodiumdynamiclights]\n\t#Lighting mode\n\tmode = \"REALTIME\"\n\tself = true\n";
    const OCU: &[u8] = b"#Iris\nshaderPack=Sildur's \xa7 Extreme.zip\nenableShaders=true\n";

    #[test]
    fn baja_y_regresa_sin_tocar_lo_demas() {
        let p = Pc::nueva();
        p.pon(OPCIONES, OPS.as_bytes());
        p.pon("config/oculus.properties", OCU);
        p.pon("config/sodiumdynamiclights-client.toml", LUZ.as_bytes());
        assert!(pon(&p.1, Nivel::Ligero).unwrap());
        let o = p.ve(OPCIONES);
        for l in ["renderDistance:6", "simulationDistance:4", "maxFps:60", "graphicsMode:0", "renderClouds:false", "particles:1",
                  "entityShadows:false", "biomeBlendRadius:0", "entityDistanceScaling:0.75", "key_key.forward:key.keyboard.w", "lang:es_mx"] {
            assert!(o.contains(&format!("{l}\r\n")), "{l}\n{o}");
        }
        assert!(p.ve("config/oculus.properties").contains("enableShaders=false"));
        assert!(p.ve("config/sodiumdynamiclights-client.toml").contains("\tmode = \"SLOW\"\n\tself"));

        // Lo que mueva después en el juego es suyo.
        assert!(!pon(&p.1, Nivel::Ligero).unwrap());
        p.pon(OPCIONES, o.replace("renderDistance:6", "renderDistance:9").replace("Clouds:false", "Clouds:\"false\"").as_bytes());
        assert!(!pon(&p.1, Nivel::Ligero).unwrap());
        assert!(pon(&p.1, Nivel::Completo).unwrap());
        assert_eq!(p.ve(OPCIONES), OPS.replace("renderDistance:16", "renderDistance:9"));
        assert_eq!(fs::read(p.1.juego().join("config/oculus.properties")).unwrap(), OCU);
        assert_eq!(p.ve("config/sodiumdynamiclights-client.toml"), LUZ);
    }

    #[test]
    fn de_un_nivel_a_otro_parte_de_lo_original() {
        let p = Pc::nueva();
        p.pon(OPCIONES, OPS.as_bytes());
        pon(&p.1, Nivel::Ligero).unwrap();
        pon(&p.1, Nivel::Equilibrado).unwrap();
        let o = p.ve(OPCIONES);
        for l in ["renderDistance:10", "simulationDistance:4", "maxFps:260", "graphicsMode:1", "renderClouds:\"fast\"", "particles:0", "entityShadows:true"] {
            assert!(o.contains(l), "{l}\n{o}");
        }
        pon(&p.1, Nivel::Completo).unwrap();
        assert_eq!(p.ve(OPCIONES), OPS);
    }

    #[test]
    fn la_primera_vez_no_hay_opciones() {
        let p = Pc::nueva();
        assert!(!pon(&p.1, Nivel::Completo).unwrap());
        assert!(!p.1.juego().join(OPCIONES).exists());
        pon(&p.1, Nivel::Ligero).unwrap();
        let o = p.ve(OPCIONES);
        assert!(o.starts_with("version:3465\n") && o.contains("\nrenderDistance:6\n"), "{o}");
        assert!(!p.1.juego().join("config/oculus.properties").exists());
        pon(&p.1, Nivel::Completo).unwrap();
        assert_eq!(p.ve(OPCIONES), VERSION);
    }
}
