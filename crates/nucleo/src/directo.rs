//! Abre Minecraft sin el launcher oficial: baja de Mojang lo que falte y arma
//! la misma orden que usaría él. Comparte `.minecraft` para no repetir archivos.

use crate::{ajustes::Ajustes, cuenta::Cuenta, descarga::Red, disco, escribe_seguro, manifiesto::Manifiesto, oficial, Rutas};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

const VERSIONES: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const DIBUJOS: &str = "https://resources.download.minecraft.net";
/// Son miles de archivos chicos: de uno en uno tardaría muchísimo.
const A_LA_VEZ: usize = 8;

#[derive(Clone, Debug, PartialEq)]
struct Pieza {
    url: String,
    sha1: String,
    tamano: u64,
    donde: PathBuf,
}

impl Pieza {
    fn de(v: &Value, donde: PathBuf) -> Result<Self> {
        let t = |k: &str| v[k].as_str().map(String::from).ok_or_else(|| anyhow!("Falta {k} en un archivo de Minecraft."));
        Ok(Self { url: t("url")?, sha1: t("sha1")?, tamano: v["size"].as_u64().unwrap_or(0), donde })
    }
    /// El tamaño basta para saber si está; `a_fondo` revisa todo el contenido.
    fn esta(&self, a_fondo: bool) -> bool {
        fs::metadata(&self.donde).is_ok_and(|m| m.is_file() && m.len() == self.tamano)
            && (!a_fondo || crate::descarga::huella_mojang(&self.donde).is_ok_and(|h| h == self.sha1))
    }
}

/// `a/b/c.jar`, sin salirse de la carpeta.
fn dentro(base: &Path, r: &str) -> Result<PathBuf> {
    if r.is_empty() || r.contains(['\\', ':']) || r.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        bail!("Ruta no permitida: {r}");
    }
    Ok(r.split('/').fold(base.to_path_buf(), |b, p| b.join(p)))
}

fn sistema() -> &'static str {
    match std::env::consts::OS {
        "macos" => "osx",
        x => x,
    }
}

/// Las reglas de Mojang: gana la última que aplica. Lo que depende de una
/// función (demo, tamaño de ventana...) no se usa.
fn permite(v: &Value, so: &str) -> bool {
    let Some(reglas) = v.get("rules").and_then(Value::as_array) else { return true };
    let mut si = false;
    for r in reglas {
        let aplica = r.get("features").is_none()
            && r["os"]["name"].as_str().is_none_or(|n| n == so)
            && r["os"]["arch"].as_str().is_none_or(|a| a == std::env::consts::ARCH);
        if aplica {
            si = r["action"] == "allow";
        }
    }
    si
}

fn lista<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}

/// Minecraft y Forge juntos.
struct Version {
    minecraft: Value,
    forge: Value,
    id: String,
    base: String,
}

impl Version {
    fn lee(mc: &Path, m: &Manifiesto) -> Result<Self> {
        let j = |id: &str| -> Result<Value> {
            let p = mc.join(format!("versions/{id}/{id}.json"));
            serde_json::from_slice(&fs::read(&p)?).with_context(|| format!("No se pudo leer {}", p.display()))
        };
        let id = m.id_forge();
        Ok(Self { minecraft: j(&m.minecraft)?, forge: j(&id)?, id, base: m.minecraft.clone() })
    }

    fn librerias(&self, mc: &Path, so: &str) -> Result<Vec<Pieza>> {
        let mut v: Vec<Pieza> = vec![];
        for l in lista(&self.forge, "libraries").chain(lista(&self.minecraft, "libraries")).filter(|l| permite(l, so)) {
            let a = &l["downloads"]["artifact"];
            // Sin dirección: la arma el instalador de Forge.
            let Some(r) = a["path"].as_str().filter(|_| a["url"].as_str().is_some_and(|u| !u.is_empty())) else { continue };
            let p = Pieza::de(a, dentro(&mc.join("libraries"), r)?)?;
            if !v.iter().any(|x| x.donde == p.donde) {
                v.push(p);
            }
        }
        Ok(v)
    }

    /// El de Minecraft y su copia con el nombre de Forge. Forge aparta de sus
    /// módulos el que se llama como la versión: con otro nombre no abre.
    fn cliente(&self, mc: &Path) -> Result<(Pieza, PathBuf)> {
        let (b, i) = (&self.base, &self.id);
        Ok((
            Pieza::de(&self.minecraft["downloads"]["client"], mc.join(format!("versions/{b}/{b}.jar")))?,
            mc.join(format!("versions/{i}/{i}.jar")),
        ))
    }

    fn indice(&self, mc: &Path) -> Result<Pieza> {
        let i = &self.minecraft["assetIndex"];
        let id = i["id"].as_str().unwrap_or("");
        Pieza::de(i, dentro(&mc.join("assets/indexes"), &format!("{id}.json"))?)
    }
}

/// Los sonidos, idiomas y dibujos que dice el índice.
fn objetos(indice: &Value, mc: &Path) -> Result<Vec<Pieza>> {
    let mut v = HashMap::new();
    for o in indice["objects"].as_object().context("El índice de Minecraft llegó dañado.")?.values() {
        let h = o["hash"].as_str().filter(|h| h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        let h = h.context("El índice de Minecraft llegó dañado.")?;
        let r = format!("{}/{h}", &h[..2]);
        v.entry(h.to_string()).or_insert(Pieza {
            url: format!("{DIBUJOS}/{r}"),
            sha1: h.into(),
            tamano: o["size"].as_u64().unwrap_or(0),
            donde: mc.join("assets/objects").join(r),
        });
    }
    Ok(v.into_values().collect())
}

fn marca(r: &Rutas) -> PathBuf {
    r.base.join("minecraft-listo")
}

/// Los miles de dibujos se revisan una vez; lo demás, siempre.
pub fn listo(mc: &Path, m: &Manifiesto, r: &Rutas) -> bool {
    let revisa = || -> Result<bool> {
        let v = Version::lee(mc, m)?;
        let (c, copia) = v.cliente(mc)?;
        Ok(fs::read_to_string(marca(r))? == v.id
            && c.esta(false)
            && fs::metadata(copia)?.len() == c.tamano
            && v.indice(mc)?.esta(false)
            && v.librerias(mc, sistema())?.iter().all(|p| p.esta(false)))
    };
    revisa().unwrap_or(false)
}

/// Baja lo que falte. `empieza` recibe cuántos bytes son.
pub fn baja(
    mc: &Path,
    m: &Manifiesto,
    r: &Rutas,
    red: &Red,
    a_fondo: bool,
    alto: &AtomicBool,
    empieza: &dyn Fn(u64),
    avance: &(dyn Fn(i64) + Sync),
) -> Result<()> {
    let _ = fs::remove_file(marca(r));
    let hoja = mc.join(format!("versions/{0}/{0}.json", m.minecraft));
    if a_fondo || !fs::read(&hoja).is_ok_and(|b| serde_json::from_slice::<Value>(&b).is_ok()) {
        let v: Value = serde_json::from_slice(&red.trae(VERSIONES, 8 << 20)?)?;
        let v = lista(&v, "versions").find(|v| v["id"] == m.minecraft.as_str()).context("Mojang ya no tiene esa versión.")?;
        baja_una(red, &Pieza { tamano: 0, ..Pieza::de(v, hoja)? }, alto, &|_| {})?;
    }
    let v = Version::lee(mc, m)?;
    let i = v.indice(mc)?;
    if !i.esta(true) {
        baja_una(red, &i, alto, &|_| {})?;
    }
    let (cliente, copia) = v.cliente(mc)?;
    let mut faltan = v.librerias(mc, sistema())?;
    faltan.push(cliente.clone());
    faltan.extend(objetos(&serde_json::from_slice(&fs::read(&i.donde)?)?, mc)?);
    faltan.retain(|p| !p.esta(a_fondo));
    let total = faltan.iter().map(|p| p.tamano).sum();
    disco::alcanza(mc, total)?;
    empieza(total);
    baja_todas(red, &faltan, alto, avance)?;
    if a_fondo || !fs::metadata(&copia).is_ok_and(|x| x.len() == cliente.tamano) {
        fs::copy(&cliente.donde, &copia).context("No pude preparar Minecraft.")?;
    }
    escribe_seguro(&marca(r), v.id.as_bytes())
}

fn baja_una(red: &Red, p: &Pieza, alto: &AtomicBool, avance: &(dyn Fn(i64) + Sync)) -> Result<()> {
    let d = red.trae_mojang(&p.url, &p.sha1, p.tamano, alto).context("No pude bajar Minecraft")?;
    // Sin esperar al disco en cada uno: si algo se corta, el tamaño o la
    // huella lo dicen después.
    fs::create_dir_all(p.donde.parent().context("Ruta sin carpeta.")?)?;
    let t = p.donde.with_file_name(format!("{}.parte", p.donde.file_name().unwrap_or_default().to_string_lossy()));
    fs::write(&t, &d).context("No pude guardar. ¿Queda espacio en el disco?")?;
    fs::rename(&t, &p.donde)?;
    avance(d.len() as i64);
    Ok(())
}

fn baja_todas(red: &Red, v: &[Pieza], alto: &AtomicBool, avance: &(dyn Fn(i64) + Sync)) -> Result<()> {
    let (turno, falla) = (AtomicUsize::new(0), Mutex::new(None));
    std::thread::scope(|s| {
        for _ in 0..A_LA_VEZ.min(v.len()) {
            s.spawn(|| {
                while let Some(p) = v.get(turno.fetch_add(1, Ordering::Relaxed)) {
                    if falla.lock().unwrap().is_some() {
                        return;
                    }
                    if let Err(e) = baja_una(red, p, alto, avance) {
                        falla.lock().unwrap().get_or_insert(e);
                        return;
                    }
                }
            });
        }
    });
    falla.into_inner().unwrap().map_or(Ok(()), Err)
}

/// Todo lo que va después de `javaw.exe`.
fn orden(v: &Version, mc: &Path, r: &Rutas, a: &Ajustes, c: &Cuenta, so: &str) -> Result<Vec<String>> {
    let t = |p: &Path| p.to_string_lossy().into_owned();
    let sep = if so == "windows" { ";" } else { ":" };
    let mut clases: Vec<String> = v.librerias(mc, so)?.iter().map(|p| t(&p.donde)).collect();
    clases.push(t(&v.cliente(mc)?.1));
    let nativos = t(&r.base.join("nativos"));
    let valores: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", c.nombre.clone()),
        ("version_name", v.id.clone()),
        ("game_directory", t(&r.juego())),
        ("assets_root", t(&mc.join("assets"))),
        ("assets_index_name", v.minecraft["assetIndex"]["id"].as_str().unwrap_or("").into()),
        ("auth_uuid", c.uuid.clone()),
        ("auth_access_token", c.sesion.clone()),
        ("clientid", String::new()),
        ("auth_xuid", String::new()),
        ("user_type", "msa".into()),
        ("version_type", "release".into()),
        ("natives_directory", nativos),
        ("launcher_name", "Zazalauncher".into()),
        ("launcher_version", env!("CARGO_PKG_VERSION").into()),
        ("classpath", clases.join(sep)),
        ("library_directory", t(&mc.join("libraries"))),
        ("classpath_separator", sep.into()),
    ]);
    let grupo = |k: &str| -> Result<Vec<String>> {
        lista(&v.minecraft["arguments"], k)
            .chain(lista(&v.forge["arguments"], k))
            .filter(|x| permite(x, so))
            .flat_map(|x| {
                let x = if x.is_object() { &x["value"] } else { x };
                x.as_str().into_iter().chain(x.as_array().into_iter().flatten().filter_map(Value::as_str))
            })
            .map(|s| llena(s, &valores))
            .collect()
    };
    let mut o: Vec<String> = oficial::java_args(a.memoria_gb).split_whitespace().map(Into::into).collect();
    o.extend(grupo("jvm")?);
    o.push(v.forge["mainClass"].as_str().context("Forge quedó incompleto.")?.into());
    o.extend(grupo("game")?);
    Ok(o)
}

/// Cambia cada `${nombre}`. Lo que se pone no se vuelve a revisar.
fn llena(s: &str, v: &HashMap<&str, String>) -> Result<String> {
    let (mut r, mut q) = (String::new(), s);
    while let Some(i) = q.find("${") {
        let f = q[i..].find('}').context("Orden de Minecraft dañada.")? + i;
        r += &q[..i];
        r += v.get(&q[i + 2..f]).with_context(|| format!("No conozco {}", &q[i..=f]))?;
        q = &q[f + 1..];
    }
    Ok(r + q)
}

pub fn abre(mc: &Path, m: &Manifiesto, r: &Rutas, a: &Ajustes, c: &Cuenta, java: &Path) -> Result<Child> {
    let v = Version::lee(mc, m)?;
    fs::create_dir_all(r.base.join("nativos"))?;
    fs::create_dir_all(r.juego())?;
    // El que no abre una ventana negra.
    let sin_consola = java.with_file_name("javaw.exe");
    let java = if sin_consola.is_file() { &sin_consola } else { java };
    Command::new(java)
        .args(orden(&v, mc, r, a, c, sistema())?)
        .current_dir(r.juego())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("No pude abrir Minecraft. Toca Reparar archivos del juego en Ajustes.")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    #[test]
    fn arma_la_orden_como_el_launcher_oficial() {
        let lib = |r: &str, u: &str| json!({ "downloads": { "artifact": { "path": r, "url": u, "sha1": "x", "size": 1 } } });
        let mut mac = lib("m/mac.jar", "https://m");
        mac["rules"] = json!([{ "action": "allow", "os": { "name": "osx" } }]);
        let v = Version {
            minecraft: json!({
                "assetIndex": { "id": "5" },
                "downloads": { "client": { "url": "https://c", "sha1": "x", "size": 1 } },
                "libraries": [lib("m/uno.jar", "https://u"), mac],
                "arguments": {
                    "jvm": [{ "rules": [{ "action": "allow", "os": { "name": "windows" } }], "value": "-Dwin" },
                            { "rules": [{ "action": "allow", "os": { "arch": "x86" } }], "value": ["-Xss1M"] },
                            "-cp", "${classpath}"],
                    "game": ["--username", "${auth_player_name}", "--gameDir", "${game_directory}",
                             { "rules": [{ "action": "allow", "features": { "is_demo_user": true } }], "value": "--demo" }],
                },
            }),
            forge: json!({
                "mainClass": "Arranca",
                "libraries": [lib("f/forge.jar", "https://f"), lib("f/armado.jar", "")],
                "arguments": { "jvm": ["-Dlib=${library_directory}${classpath_separator}x", "-Dv=${version_name}.jar"], "game": ["--launchTarget", "forgeclient"] },
            }),
            id: "1.20.1-forge-47".into(),
            base: "1.20.1".into(),
        };
        let c: Cuenta = serde_json::from_value(json!({ "nombre": "${raro}", "uuid": "u", "renovar": "", "sesion": "s", "desde": 0, "hasta": 0 })).unwrap();
        let a = Ajustes { memoria_gb: 6, cerrar_al_jugar: true, graficos: crate::equipo::Nivel::Completo, directo: true };
        let o = orden(&v, Path::new("mc"), &Rutas::nuevas("z"), &a, &c, "windows").unwrap();
        let i = o.iter().position(|x| x == "-Dwin").unwrap();
        assert_eq!(o[0], "-Xmx6G");
        assert_eq!(o[i + 1], "-cp");
        let clases: Vec<String> = o[i + 2].split(';').map(|x| x.replace('\\', "/")).collect();
        assert_eq!(clases, ["mc/libraries/f/forge.jar", "mc/libraries/m/uno.jar", "mc/versions/1.20.1-forge-47/1.20.1-forge-47.jar"]);
        assert!(o[i + 3].ends_with(";x"));
        assert_eq!(o[i + 4], "-Dv=1.20.1-forge-47.jar");
        assert_eq!(o[i + 5..i + 9], ["Arranca", "--username", "${raro}", "--gameDir"]);
        assert_eq!(o[i + 10..], ["--launchTarget", "forgeclient"]);
    }

    #[test]
    fn no_escribe_fuera_de_su_carpeta() {
        for r in ["../x", "a/../../x", "/x", "a//b", "c:/x", "a\\b", ""] {
            assert!(dentro(Path::new("b"), r).is_err(), "{r}");
        }
        assert!(objetos(&json!({ "objects": { "a": { "hash": "../../../../../../../../../../../../../xx", "size": 1 } } }), Path::new("m")).is_err());
    }
}
