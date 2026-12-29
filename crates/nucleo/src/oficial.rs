//! El launcher oficial de Minecraft: ahí vive la cuenta de cada jugador.
//! Aquí solo se agrega un perfil y se abre; nunca se leen las cuentas.

use crate::{ajustes::Ajustes, escribe_seguro, manifiesto::Manifiesto, Rutas};
use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const PERFIL: &str = "zazazines";
const TIENDA: &str = "Microsoft.4297127D64EC6_8wekyb3d8bbwe";

pub fn carpeta_minecraft() -> Result<PathBuf> {
    Ok(match std::env::var_os("APPDATA") {
        Some(a) => PathBuf::from(a).join(".minecraft"),
        None => crate::casa()?.join(".minecraft"),
    })
}

fn listas(mc: &Path) -> Vec<PathBuf> {
    ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"]
        .iter()
        .map(|n| mc.join(n))
        .filter(|p| p.is_file())
        .collect()
}

/// Sin esto, el instalador de Forge tampoco funciona.
pub fn revisa(mc: &Path) -> Result<()> {
    if listas(mc).is_empty() {
        bail!("Abre una vez el launcher oficial de Minecraft, entra con tu cuenta y vuelve aquí.");
    }
    Ok(())
}

/// El instalador de Forge pide la lista de perfiles aunque no se use el
/// launcher oficial. Si no hay, se deja una vacía.
pub fn prepara(mc: &Path) -> Result<()> {
    if listas(mc).is_empty() {
        escribe_seguro(&mc.join("launcher_profiles.json"), br#"{"profiles":{},"settings":{},"version":3}"#)?;
    }
    Ok(())
}

/// Qué hay abierto ahora mismo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Abiertos {
    pub launcher: bool,
    /// Números de proceso.
    pub juego: Vec<u32>,
}

/// Recuerda los procesos ya vistos para que preguntar seguido cueste poco.
#[derive(Default)]
pub struct Procesos(sysinfo::System);

impl Procesos {
    /// `carpeta` es la del juego de zazazines: otro Minecraft no cuenta.
    pub fn mira(&mut self, carpeta: &Path) -> Abiertos {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let que = ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet);
        self.0.refresh_processes_specifics(ProcessesToUpdate::All, true, que);
        let mut a = Abiertos::default();
        for p in self.0.processes().values() {
            let n = p.name().to_string_lossy();
            a.launcher |= n.eq_ignore_ascii_case("MinecraftLauncher.exe") || n.eq_ignore_ascii_case("Minecraft.exe");
            if es_el_juego(&n, p.cmd().iter().map(|c| c.to_string_lossy()), carpeta) {
                a.juego.push(p.pid().as_u32());
            }
        }
        a
    }

    /// De estos, los que siguen abiertos.
    pub fn vivos(&mut self, pids: &[u32]) -> Vec<u32> {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate};
        let son: Vec<Pid> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
        self.0.refresh_processes_specifics(ProcessesToUpdate::Some(&son), true, ProcessRefreshKind::nothing());
        son.into_iter().filter(|p| self.0.process(*p).is_some()).map(Pid::as_u32).collect()
    }
}

/// El juego es un Java abierto con nuestra carpeta como `--gameDir`.
fn es_el_juego<S: AsRef<str>>(nombre: &str, orden: impl Iterator<Item = S>, carpeta: &Path) -> bool {
    let nombre = nombre.to_ascii_lowercase();
    let Some("java" | "javaw") = nombre.strip_suffix(".exe").or(Some(&nombre)) else { return false };
    let igual = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let carpeta = igual(&carpeta.to_string_lossy());
    let mut antes = false;
    for c in orden {
        let c = c.as_ref();
        if antes {
            return !carpeta.is_empty() && igual(c) == carpeta;
        }
        antes = c == "--gameDir";
    }
    false
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reconoce_solo_nuestro_juego() {
        let c = Path::new(r"C:\Users\Ana\AppData\Roaming\Zazalauncher\juego");
        let con = |n: &str, d: &str| es_el_juego(n, ["x", "--gameDir", d, "--uuid"].iter(), c);
        assert!(con("javaw.exe", r"C:\Users\Ana\AppData\Roaming\Zazalauncher\juego"));
        assert!(con("java.exe", r"c:/users/ana/appdata/roaming/zazalauncher/juego/"));
        assert!(!con("javaw.exe", r"C:\Users\Ana\AppData\Roaming\.minecraft"));
        assert!(!con("chrome.exe", r"C:\Users\Ana\AppData\Roaming\Zazalauncher\juego"));
        assert!(!es_el_juego("javaw.exe", ["-jar", "forge.jar"].iter(), c));
    }
}

/// El instalador de Forge agrega un perfil "forge" sin mods, y el launcher
/// oficial lo elige antes que el nuestro. Esto deja los perfiles como estaban
/// antes de instalar.
pub struct PerfilForge(Vec<(PathBuf, Option<Value>)>);

impl PerfilForge {
    pub fn recuerda(mc: &Path) -> Self {
        let de = |p: &PathBuf| -> Option<Value> {
            let v: Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
            v.get("profiles")?.get("forge").cloned()
        };
        Self(listas(mc).into_iter().map(|p| { let f = de(&p); (p, f) }).collect())
    }
    pub fn restaura(self) -> Result<()> {
        for (p, antes) in self.0 {
            let mut v: Value = serde_json::from_slice(&std::fs::read(&p)?)?;
            let Some(perfiles) = v.get_mut("profiles").and_then(Value::as_object_mut) else {
                continue;
            };
            if perfiles.get("forge") == antes.as_ref() {
                continue;
            }
            match antes {
                Some(a) => perfiles.insert("forge".into(), a),
                None => perfiles.shift_remove("forge"),
            };
            escribe_seguro(&p, &serde_json::to_vec_pretty(&v)?)?;
        }
        Ok(())
    }
}

/// Agrega o actualiza solo el perfil de zazazines. `ahora` es una fecha ISO.
pub fn pon_perfil(mc: &Path, m: &Manifiesto, a: &Ajustes, r: &Rutas, ahora: &str) -> Result<()> {
    revisa(mc)?;
    for lista in listas(mc) {
        let texto = std::fs::read(&lista)?;
        let mut v: Value = serde_json::from_slice(&texto)
            .context("No pude leer los perfiles del launcher oficial. No los toqué.")?;
        let Some(raiz) = v.as_object_mut() else {
            bail!("Los perfiles del launcher oficial tienen un formato que no conozco.")
        };
        let Some(perfiles) =
            raiz.entry("profiles").or_insert_with(|| Value::Object(Map::new())).as_object_mut()
        else {
            bail!("Los perfiles del launcher oficial tienen un formato que no conozco.")
        };
        let p = perfiles.entry(PERFIL).or_insert_with(|| json!({ "created": ahora }));
        if !p.is_object() {
            *p = json!({ "created": ahora });
        }
        p["name"] = json!("zazazines");
        p["type"] = json!("custom");
        p["icon"] = json!("Crafting_Table");
        p["lastUsed"] = json!(ahora);
        p["lastVersionId"] = json!(m.id_forge());
        p["gameDir"] = json!(r.juego().to_string_lossy());
        p["javaArgs"] = json!(java_args(a.memoria_gb));
        let nuevo = serde_json::to_vec_pretty(&v)?;
        // Copia de la lista original, solo la primera vez.
        let copia = lista.with_extension("json.antes-de-zazazines");
        if !copia.exists() {
            std::fs::write(&copia, &texto)?;
        }
        escribe_seguro(&lista, &nuevo)?;
    }
    Ok(())
}

/// Los mismos ajustes que usa Mojang, cambiando solo la memoria.
pub fn java_args(gb: u32) -> String {
    format!(
        "-Xmx{gb}G -XX:+UnlockExperimentalVMOptions -XX:+UseG1GC -XX:G1NewSizePercent=20 \
         -XX:G1ReservePercent=20 -XX:MaxGCPauseMillis=50 -XX:G1HeapRegionSize=32M"
    )
}

/// Fecha actual como la escribe el launcher oficial.
pub fn ahora() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    fecha_iso(s)
}

pub fn fecha_iso(s: u64) -> String {
    // Días a fecha civil (algoritmo de Howard Hinnant).
    let z = (s / 86400) as i64 + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    let a = yoe + era * 400 + i64::from(mes <= 2);
    let t = s % 86400;
    format!("{a:04}-{mes:02}-{d:02}T{:02}:{:02}:{:02}.000Z", t / 3600, t / 60 % 60, t % 60)
}

/// Java que ya trae el launcher oficial, en sus dos versiones.
pub fn javas(mc: &Path) -> Vec<PathBuf> {
    let dentro = "java-runtime-gamma/windows-x64/java-runtime-gamma/bin/java.exe";
    let mut v = vec![mc.join("runtime").join(dentro)];
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(
            PathBuf::from(l)
                .join("Packages")
                .join(TIENDA)
                .join("LocalCache/Local/runtime")
                .join(dentro),
        );
    }
    if let Some(p) = std::env::var_os("ProgramFiles(x86)") {
        v.push(PathBuf::from(p).join("Minecraft Launcher/runtime").join(dentro));
    }
    v
}

#[cfg(windows)]
pub fn abre() -> Result<()> {
    use std::process::Command;
    if let Some(p) = std::env::var_os("ProgramFiles(x86)") {
        let exe = PathBuf::from(p).join("Minecraft Launcher/MinecraftLauncher.exe");
        if exe.is_file() {
            Command::new(exe).spawn()?;
            return Ok(());
        }
    }
    let instalado = std::env::var_os("LOCALAPPDATA")
        .is_some_and(|l| PathBuf::from(l).join("Packages").join(TIENDA).is_dir());
    if instalado {
        Command::new("explorer.exe")
            .arg(format!("shell:AppsFolder\\{TIENDA}!Minecraft"))
            .spawn()?;
        return Ok(());
    }
    bail!("No encontré el launcher oficial de Minecraft. Instálalo y vuelve a intentar.")
}

#[cfg(not(windows))]
pub fn abre() -> Result<()> {
    bail!("Abrir el juego solo funciona en Windows.")
}
