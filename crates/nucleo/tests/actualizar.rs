//! Pruebas de punta a punta contra un servidor local, sin internet.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use zaza_nucleo::{ajustes::*, descarga::*, equipo::Nivel, firma, instalar::*, manifiesto::*, oficial, sincroniza, Rutas};

#[derive(Clone, Default)]
struct Sitio {
    cosas: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// Corta la primera respuesta de esta ruta a la mitad.
    corta: Arc<Mutex<Option<String>>>,
    pedidos: Arc<Mutex<Vec<String>>>,
    puerto: u16,
}

impl Sitio {
    fn abre() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let s = Sitio { puerto: l.local_addr().unwrap().port(), ..Default::default() };
        let c = s.clone();
        std::thread::spawn(move || {
            for t in l.incoming().flatten() {
                let c = c.clone();
                std::thread::spawn(move || c.atiende(t));
            }
        });
        s
    }
    fn atiende(&self, mut t: std::net::TcpStream) {
        let mut lineas = BufReader::new(t.try_clone().unwrap()).lines();
        let Some(Ok(p)) = lineas.next() else { return };
        let ruta = p.split(' ').nth(1).unwrap().to_string();
        let mut desde = None;
        for l in lineas.map_while(Result::ok) {
            if l.is_empty() {
                break;
            }
            if let Some(r) = l.to_lowercase().strip_prefix("range: bytes=") {
                desde = r.trim_end_matches('-').parse::<usize>().ok();
            }
        }
        self.pedidos.lock().unwrap().push(format!("{ruta} {}", desde.unwrap_or(0)));
        let Some(d) = self.cosas.lock().unwrap().get(&ruta).cloned() else {
            let _ = write!(t, "HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        };
        let d = &d[desde.unwrap_or(0)..];
        let est = if desde.is_some() { "206 Parte" } else { "200 OK" };
        let _ = write!(t, "HTTP/1.1 {est}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", d.len());
        let corta = self.corta.lock().unwrap().take_if(|c| *c == ruta).is_some();
        let _ = t.write_all(if corta { &d[..d.len() / 2] } else { d });
    }
    fn url(&self, r: &str) -> String {
        format!("http://127.0.0.1:{}{r}", self.puerto)
    }
    fn pon(&self, r: &str, d: &[u8]) -> Remoto {
        self.cosas.lock().unwrap().insert(r.into(), d.to_vec());
        Remoto { url: self.url(r), sha256: sha(d), tamano: d.len() as u64 }
    }
    fn archivo(&self, ruta: &str, d: &[u8]) -> Archivo {
        let r = self.pon(&format!("/{}", sha(d)), d);
        Archivo { ruta: ruta.into(), sha256: r.sha256, tamano: r.tamano, origen: Origen::Url(r.url), solo_si_falta: false }
    }
}

fn sha(d: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(d))
}

#[derive(Default)]
struct Mira(AtomicI64, Mutex<Vec<(Etapa, u64)>>);
impl Aviso for Mira {
    fn etapa(&self, e: Etapa, t: u64) {
        self.0.store(0, Ordering::SeqCst);
        self.1.lock().unwrap().push((e, t));
    }
    fn avance(&self, b: i64) {
        self.0.fetch_add(b, Ordering::SeqCst);
    }
}

struct Mesa {
    _d: tempfile::TempDir,
    s: Sitio,
    m: Motor,
    privada: String,
    numero: u64,
    base: Option<Remoto>,
}

impl Mesa {
    fn nueva() -> Self {
        let d = tempfile::tempdir().unwrap();
        let s = Sitio::abre();
        let (privada, publica) = firma::nueva_clave();
        let mc = d.path().join(".minecraft");
        fs::create_dir_all(&mc).unwrap();
        fs::write(mc.join("launcher_profiles.json"), r#"{"profiles":{"mio":{"name":"Mio","raro":1}},"settings":{"x":true},"version":3}"#).unwrap();
        let m = Motor {
            rutas: Rutas::nuevas(d.path().join("zaza")),
            minecraft: mc,
            carpetas: vec![],
            red: Red::default(),
            url: s.url("/actualizacion.json"),
            publica,
        };
        let mesa = Mesa { _d: d, s, m, privada, numero: 0, base: None };
        mesa.finge_forge();
        mesa
    }
    fn finge_forge(&self) {
        for f in ["versions/1.20.1-forge-47.4.10/1.20.1-forge-47.4.10.json",
                  "libraries/net/minecraftforge/forge/1.20.1-47.4.10/forge-1.20.1-47.4.10-client.jar"] {
            let p = self.m.minecraft.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "x").unwrap();
        }
    }
    fn publica(&mut self, archivos: Vec<Archivo>) -> Manifiesto {
        self.numero += 1;
        let m = Manifiesto {
            formato: 1, numero: self.numero, version: format!("v{}", self.numero),
            minecraft: "1.20.1".into(), forge: "47.4.10".into(),
            instalador: self.s.pon("/forge.jar", b"instalador"), java: self.s.pon("/java.zip", b"zip"),
            base: self.base.clone(), launcher: None, novedades: vec![], archivos,
        };
        let datos = serde_json::to_string(&m).unwrap();
        let firma = firma::firma(&self.privada, datos.as_bytes()).unwrap();
        self.s.pon("/actualizacion.json", &serde_json::to_vec(&Sobre { datos, firma }).unwrap());
        m
    }
    fn corre(&self, reparar: bool) -> anyhow::Result<Fin> {
        let (m, _) = self.m.consulta()?;
        self.m.actualiza(&m, &Ajustes { memoria_gb: 6, cerrar_al_jugar: true, graficos: Nivel::Completo, directo: false }, reparar, &AtomicBool::new(false), &Mira::default())
    }
    fn lee(&self, r: &str) -> Option<String> {
        fs::read_to_string(self.m.rutas.juego().join(r)).ok()
    }
    fn pon(&self, r: &str, t: &str) {
        let p = self.m.rutas.juego().join(r);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap();
    }
}

#[test]
fn baja_solo_lo_que_cambia_y_respeta_lo_del_jugador() {
    let mut t = Mesa::nueva();
    let (a, b, b2, c) = (t.s.archivo("mods/a.jar", b"A1"), t.s.archivo("mods/b.jar", b"B1"),
                         t.s.archivo("mods/b.jar", b"B22"), t.s.archivo("mods/c.jar", b"C1"));
    let mut op = t.s.archivo("options.txt", b"base");
    op.solo_si_falta = true;
    t.publica(vec![a.clone(), b, op.clone()]);
    assert!(matches!(t.corre(false).unwrap(), Fin::Listo));
    assert_eq!(t.lee("mods/b.jar").unwrap(), "B1");
    assert_eq!(t.lee("options.txt").unwrap(), "base");
    t.pon("options.txt", "mis controles");
    t.pon("mods/mio.jar", "mio");
    t.pon("saves/mundo/level.dat", "mundo");

    t.s.pedidos.lock().unwrap().clear();
    let m = t.publica(vec![a, b2, c, op]);
    assert_eq!(t.m.al_dia(&m, false).unwrap(), (false, 5));
    t.corre(false).unwrap();
    assert_eq!(t.s.pedidos.lock().unwrap().iter().filter(|p| p.len() > 60).count(), 2);
    assert_eq!(t.lee("mods/b.jar").unwrap(), "B22");
    assert_eq!(t.lee("mods/c.jar").unwrap(), "C1");
    assert_eq!(t.lee("options.txt").unwrap(), "mis controles");
    assert!(t.m.al_dia(&m, false).unwrap().0);

    // Se quita lo que ya no está en la lista, nunca lo que puso el jugador.
    t.publica(vec![]);
    t.corre(false).unwrap();
    assert!(t.lee("mods/a.jar").is_none());
    assert_eq!(t.lee("mods/mio.jar").unwrap(), "mio");
    assert_eq!(t.lee("saves/mundo/level.dat").unwrap(), "mundo");
    assert_eq!(t.lee("options.txt").unwrap(), "mis controles");
}

#[test]
fn sigue_una_descarga_cortada() {
    let mut t = Mesa::nueva();
    let grande: Vec<u8> = (0..400_000u32).map(|i| i as u8).collect();
    let a = t.s.archivo("mods/g.jar", &grande);
    *t.s.corta.lock().unwrap() = Some(format!("/{}", a.sha256));
    let m = t.publica(vec![a.clone()]);
    let mira = Mira::default();
    let plan = sincroniza::planea(&m, &t.m.rutas, false).unwrap();
    sincroniza::descarga(&plan, &t.m.rutas, &t.m.red, &[], &AtomicBool::new(false), &|n| mira.avance(n)).unwrap();
    assert_eq!(mira.0.load(Ordering::SeqCst), 400_000, "el progreso debe cuadrar");
    let p = t.s.pedidos.lock().unwrap().clone();
    assert_eq!(p.len(), 2);
    assert!(!p[1].ends_with(" 0"), "debió seguir, no empezar de nuevo: {p:?}");
}

#[test]
fn archivo_danado_no_cambia_nada() {
    let mut t = Mesa::nueva();
    let a = t.s.archivo("mods/a.jar", b"A1");
    t.publica(vec![a]);
    t.corre(false).unwrap();
    let (a2, b) = (t.s.archivo("mods/a.jar", b"A2"), t.s.archivo("mods/b.jar", b"B1"));
    t.s.cosas.lock().unwrap().insert(format!("/{}", b.sha256), b"XX".to_vec());
    t.publica(vec![a2, b]);
    assert!(format!("{:#}", t.corre(false).unwrap_err()).contains("dañado"));
    assert_eq!(t.lee("mods/a.jar").unwrap(), "A1");
}

#[test]
fn si_falla_a_la_mitad_vuelve_a_como_estaba() {
    let mut t = Mesa::nueva();
    let (a, b) = (t.s.archivo("mods/a.jar", b"A1"), t.s.archivo("mods/b.jar", b"B1"));
    t.publica(vec![a, b]);
    t.corre(false).unwrap();
    // `config` es un archivo: no se puede crear config/z.toml adentro.
    fs::write(t.m.rutas.juego().join("config"), "estorbo").unwrap();
    let nuevos = vec![t.s.archivo("mods/a.jar", b"A2"), t.s.archivo("config/z.toml", b"Z")];
    t.publica(nuevos);
    assert!(t.corre(false).is_err());
    assert_eq!(t.lee("mods/a.jar").unwrap(), "A1");
    assert_eq!(t.lee("mods/b.jar").unwrap(), "B1");
    assert!(!t.m.rutas.cambio().exists());
    fs::remove_file(t.m.rutas.juego().join("config")).unwrap();
    t.corre(false).unwrap();
    assert_eq!(t.lee("mods/a.jar").unwrap(), "A2");
    assert!(t.lee("mods/b.jar").is_none());
}

#[test]
fn se_recupera_de_un_apagon() {
    let t = Mesa::nueva();
    let r = &t.m.rutas;
    // Paso 1 hecho, paso 2 con el viejo ya guardado y sin el nuevo, paso 3 sin empezar.
    t.pon("mods/a.jar", "A2");
    t.pon("mods/c.jar", "C1");
    fs::create_dir_all(r.respaldo().join("mods")).unwrap();
    fs::write(r.respaldo().join("mods/a.jar"), "A1").unwrap();
    fs::write(r.respaldo().join("mods/b.jar"), "B1").unwrap();
    let (x, y, z) = (sha(b"A2"), sha(b"B2"), sha(b"C2"));
    fs::write(r.cambio(), format!(r#"[{{"ruta":"mods/a.jar","habia":true,"sha256":"{x}"}},{{"ruta":"mods/b.jar","habia":true,"sha256":"{y}"}},{{"ruta":"mods/c.jar","habia":true,"sha256":"{z}"}}]"#)).unwrap();
    sincroniza::recupera(r).unwrap();
    for (f, v) in [("a", "A1"), ("b", "B1"), ("c", "C1")] {
        assert_eq!(t.lee(&format!("mods/{f}.jar")).unwrap(), v);
    }
    assert!(!r.cambio().exists());
}

#[test]
fn rechaza_firma_falsa_y_listas_viejas() {
    let mut t = Mesa::nueva();
    t.publica(vec![]);
    let vieja = t.s.cosas.lock().unwrap()["/actualizacion.json"].clone();
    t.publica(vec![]);
    t.corre(false).unwrap();
    t.s.pon("/actualizacion.json", &vieja);
    assert!(t.corre(false).unwrap_err().to_string().contains("más vieja"));
    let otra = firma::nueva_clave().0;
    t.privada = otra;
    t.publica(vec![]);
    assert!(t.corre(false).unwrap_err().to_string().contains("no está firmada"));
}

#[test]
fn sin_internet_usa_la_ultima_lista() {
    let mut t = Mesa::nueva();
    t.publica(vec![]);
    assert!(t.m.consulta().unwrap().1);
    t.s.cosas.lock().unwrap().clear();
    let (m, en_linea) = t.m.consulta().unwrap();
    assert!(!en_linea && m.version == "v1");
}

#[test]
fn rutas_peligrosas() {
    for r in ["../x", "mods/../../x", "/etc/x", "C:/x", "mods\\x", "mods/", "mods", "saves/a", "mods/a:b",
              "mods/CON.txt", "mods/x.", "otro/x", "mods//x", "mods/com1", "options.txt/x"] {
        assert!(revisa_ruta(r).is_err(), "{r}");
    }
    for r in ["mods/a b+[1.20.1].jar", "config/x/y.toml", "options.txt", "mods/complementos.jar"] {
        assert!(revisa_ruta(r).is_ok(), "{r}");
    }
    assert!(revisa_url("http://ejemplo.com/x").is_err());
    assert!(revisa_url("http://127.0.0.1.malo.com/x").is_err());
}

#[test]
fn encuentra_en_la_pc_lo_que_no_se_puede_bajar() {
    let mut t = Mesa::nueva();
    let desc = t.m.rutas.base.join("Downloads");
    fs::create_dir_all(&desc).unwrap();
    t.m.carpetas = vec![desc.clone()];
    let a = Archivo { ruta: "mods/p.jar".into(), sha256: sha(b"P1"), tamano: 2,
        origen: Origen::Pagina("https://www.curseforge.com/x".into()), solo_si_falta: false };
    t.publica(vec![a]);
    fs::write(desc.join("otro.jar"), "ZZ").unwrap();
    let Fin::Faltan(f) = t.corre(false).unwrap() else { panic!() };
    assert_eq!(f.len(), 1);
    assert!(t.lee("mods/p.jar").is_none());
    fs::write(desc.join("p (1).jar"), "P1").unwrap();
    assert!(matches!(t.corre(false).unwrap(), Fin::Listo));
    assert_eq!(t.lee("mods/p.jar").unwrap(), "P1");
    assert!(desc.join("p (1).jar").exists(), "no se lleva el del jugador");
}

#[test]
fn reparar_encuentra_un_mod_cambiado_sin_que_se_note() {
    let mut t = Mesa::nueva();
    let a = t.s.archivo("mods/a.jar", b"A1");
    let m = t.publica(vec![a]);
    t.corre(false).unwrap();
    let p = t.m.rutas.juego().join("mods/a.jar");
    let f = fs::metadata(&p).unwrap().modified().unwrap();
    fs::write(&p, "XX").unwrap();
    fs::File::options().write(true).open(&p).unwrap().set_modified(f).unwrap();
    assert!(t.m.al_dia(&m, false).unwrap().0);
    assert!(!sincroniza::planea(&m, &t.m.rutas, true).unwrap().vacio());
}

#[test]
fn el_perfil_no_toca_los_demas() {
    let mut t = Mesa::nueva();
    t.publica(vec![]);
    t.corre(false).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&fs::read(t.m.minecraft.join("launcher_profiles.json")).unwrap()).unwrap();
    assert_eq!(v["profiles"]["mio"]["raro"], 1);
    assert_eq!(v["settings"]["x"], true);
    let p = &v["profiles"]["zazazines"];
    assert_eq!(p["lastVersionId"], "1.20.1-forge-47.4.10");
    assert!(p["javaArgs"].as_str().unwrap().starts_with("-Xmx6G "));
    assert_eq!(oficial::fecha_iso(1_709_210_096), "2024-02-29T12:34:56.000Z");
}

#[cfg(unix)]
#[test]
fn si_forge_falla_los_mods_no_cambian() {
    use std::os::unix::fs::PermissionsExt;
    let mut t = Mesa::nueva();
    fs::remove_dir_all(t.m.minecraft.join("versions")).unwrap();
    let java: &std::path::Path = &oficial::javas(&t.m.minecraft)[0];
    fs::create_dir_all(java.parent().unwrap()).unwrap();
    let guion = |s: &str| {
        fs::write(java, format!("#!/bin/sh\n{s}\n")).unwrap();
        fs::set_permissions(java, fs::Permissions::from_mode(0o755)).unwrap();
    };
    guion("echo algo salio mal; exit 1");
    let a = t.s.archivo("mods/a.jar", b"A1");
    t.publica(vec![a]);
    assert!(t.corre(false).unwrap_err().to_string().contains("Forge no se pudo instalar"));
    assert!(t.lee("mods/a.jar").is_none());
    // Como el instalador real: deja su propio perfil "forge".
    guion(r#"echo '{"profiles":{"mio":{"name":"Mio"},"forge":{"name":"forge"}}}' > "$4/launcher_profiles.json"; [ "$3" = --installClient ] && mkdir -p "$4/versions/1.20.1-forge-47.4.10" && echo x > "$4/versions/1.20.1-forge-47.4.10/1.20.1-forge-47.4.10.json""#);
    assert!(matches!(t.corre(false).unwrap(), Fin::Listo));
    assert_eq!(t.lee("mods/a.jar").unwrap(), "A1");
    let v: serde_json::Value = serde_json::from_slice(&fs::read(t.m.minecraft.join("launcher_profiles.json")).unwrap()).unwrap();
    let nombres: Vec<_> = v["profiles"].as_object().unwrap().keys().collect();
    assert_eq!(nombres, ["mio", "zazazines"], "el perfil de Forge no debe quedarse");
}

#[test]
fn la_primera_vez_trae_lo_del_jugador() {
    let mut t = Mesa::nueva();
    let inst = t.m.rutas.base.parent().unwrap().join("Instances");
    let pon = |i: &str, r: &str, d: &str| {
        let p = inst.join(i).join(r);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, d).unwrap();
    };
    for (i, quien) in [("Bosses TESTER", "prueba"), ("Bosses", "mio"), ("Navidad", "otro")] {
        pon(i, "options.txt", quien);
        pon(i, "config/x/a.toml", quien);
        pon(i, "xaero/mapa.zip", quien);
        pon(i, "saves/mundo/level.dat", "pesado");
        pon(i, "minecraftinstance.json", "{}");
        pon(i, if quien == "otro" { "mods/navidad.jar" } else { "mods/a.jar" }, "A1");
        std::thread::sleep(std::time::Duration::from_millis(15));
        t.m.carpetas.push(inst.join(i).join("mods"));
    }
    t.pon("xaero/mapa.zip", "ya estaba");
    let a = t.s.archivo("mods/a.jar", b"A1");
    t.publica(vec![a]);
    t.corre(false).unwrap();
    assert_eq!(t.lee("options.txt").unwrap(), "mio", "la última usada, no otro modpack");
    assert_eq!(t.lee("config/x/a.toml").unwrap(), "mio");
    assert_eq!(t.lee("xaero/mapa.zip").unwrap(), "ya estaba");
    assert!(t.lee("saves/mundo/level.dat").is_none() && t.lee("minecraftinstance.json").is_none());
    assert!(inst.join("Bosses/options.txt").exists());
    // Solo pasa una vez: lo que el jugador borre después no regresa.
    fs::remove_file(t.m.rutas.juego().join("config/x/a.toml")).unwrap();
    t.publica(vec![]);
    t.corre(false).unwrap();
    assert!(t.lee("config/x/a.toml").is_none());
}

#[test]
fn pagina_de_curseforge_que_baja_sola() {
    let f = zaza_nucleo::sincroniza::pagina_que_baja;
    assert_eq!(
        f("https://www.curseforge.com/minecraft/mc-mods/exo-mechs/files/9297091"),
        "https://www.curseforge.com/minecraft/mc-mods/exo-mechs/download/9297091"
    );
    for u in ["https://www.curseforge.com/minecraft/modpacks/bosses-world", "https://otro.com/a/files/9"] {
        assert_eq!(f(u), u);
    }
}

fn modpack(archivos: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for (n, d) in archivos {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d.as_bytes()).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn quien_no_tiene_el_modpack_recibe_sus_configuraciones() {
    let mut t = Mesa::nueva();
    // Como quien ya había instalado con un launcher anterior.
    let a = t.s.archivo("mods/a.jar", b"A1");
    t.publica(vec![a.clone()]);
    t.corre(false).unwrap();
    t.pon("config/a.toml", "de fabrica");
    t.pon("resourcepacks/mio.zip", "mio");
    let zip = modpack(&[
        ("manifest.json", "{}"),
        ("overrides/config/a.toml", "del modpack"),
        ("overrides/config/x/malo.dll", "programa"),
        ("overrides/../fuera.txt", "fuera"),
        ("overrides/config/../../fuera.txt", "fuera"),
        ("overrides/mods/otro.jar", "mod"),
        ("overrides/menu.jpg", "fondo"),
        ("overrides/leeme.txt", "basura"),
        ("overrides/resourcepacks/mio.zip", "suyo"),
        ("overrides/mybossfightmusic/music/Boss.ogg", "musica"),
    ]);
    t.base = Some(t.s.pon("/modpack.zip", &zip));
    let m = t.publica(vec![a.clone()]);
    let (listo, bytes) = t.m.al_dia(&m, false).unwrap();
    assert!(!listo && bytes == zip.len() as u64);
    t.corre(false).unwrap();
    assert_eq!(t.lee("config/a.toml").unwrap(), "del modpack");
    assert_eq!(fs::read_to_string(t.m.rutas.base.join("config-anterior/config/a.toml")).unwrap(), "de fabrica");
    assert_eq!(t.lee("mybossfightmusic/music/Boss.ogg").unwrap(), "musica");
    assert_eq!(t.lee("resourcepacks/mio.zip").unwrap(), "mio");
    for no in ["config/x/malo.dll", "mods/otro.jar", "leeme.txt", "../fuera.txt", "fuera.txt"] {
        assert!(t.lee(no).is_none(), "{no}");
    }
    assert_eq!(t.lee("menu.jpg").unwrap(), "fondo");
    assert!(t.m.al_dia(&m, false).unwrap().0);
    // Una sola vez: después las configuraciones son del jugador.
    t.pon("config/a.toml", "cambiado por el jugador");
    let m = t.publica(vec![a]);
    t.corre(false).unwrap();
    assert_eq!(t.lee("config/a.toml").unwrap(), "cambiado por el jugador");
    // Quien lo puso con la 0.1.5 recibe las imágenes sin perder sus cambios.
    fs::write(t.m.rutas.base.join("modpack"), "").unwrap();
    fs::remove_file(t.m.rutas.juego().join("menu.jpg")).unwrap();
    assert!(!t.m.al_dia(&m, false).unwrap().0);
    t.corre(false).unwrap();
    assert_eq!(t.lee("menu.jpg").unwrap(), "fondo");
    assert_eq!(t.lee("config/a.toml").unwrap(), "cambiado por el jugador");
}

#[test]
fn quien_ya_tenia_el_modpack_conserva_lo_suyo() {
    let mut t = Mesa::nueva();
    let i = t.m.rutas.base.parent().unwrap().join("Instances/Bosses");
    for (r, d) in [("mods/a.jar", "A1"), ("config/a.toml", "mio"), ("options.txt", "x")] {
        fs::create_dir_all(i.join(r).parent().unwrap()).unwrap();
        fs::write(i.join(r), d).unwrap();
    }
    t.m.carpetas.push(i.join("mods"));
    t.base = Some(t.s.pon("/modpack.zip", &modpack(&[("overrides/config/a.toml", "del modpack")])));
    let a = t.s.archivo("mods/a.jar", b"A1");
    let m = t.publica(vec![a]);
    t.corre(false).unwrap();
    assert_eq!(t.lee("config/a.toml").unwrap(), "mio");
    assert!(t.m.al_dia(&m, false).unwrap().0);
}

#[test]
fn la_lista_manda_sobre_el_modpack() {
    let mut t = Mesa::nueva();
    let menu = t.s.archivo("config/menu.txt", b"zazazines");
    t.publica(vec![menu.clone()]);
    t.corre(false).unwrap();
    t.base = Some(t.s.pon("/modpack.zip", &modpack(&[("overrides/config/menu.txt", "original"), ("overrides/config/b.toml", "b")])));
    t.publica(vec![menu]);
    t.corre(false).unwrap();
    assert_eq!(t.lee("config/menu.txt").unwrap(), "zazazines");
    assert_eq!(t.lee("config/b.toml").unwrap(), "b");
}

/// Con el modpack de verdad: ZAZA_MODPACK=ruta cargo test -- --ignored
#[test]
#[ignore]
fn el_modpack_de_verdad() {
    let d = tempfile::tempdir().unwrap();
    let r = Rutas::nuevas(d.path().join("zaza"));
    zaza_nucleo::importar::pon_base(std::env::var("ZAZA_MODPACK").unwrap().as_ref(), &r, &Mesa::nueva().publica(vec![])).unwrap();
    let cuenta = |c: &str| {
        let mut n = 0;
        let mut por = vec![r.juego().join(c)];
        while let Some(p) = por.pop() {
            for e in fs::read_dir(p).unwrap().flatten() {
                if e.path().is_dir() { por.push(e.path()) } else { n += 1 }
            }
        }
        n
    };
    assert_eq!((cuenta("config"), cuenta("mybossfightmusic"), cuenta("mybossfightmusic/music")), (893, 14, 13));
    assert!(r.juego().join("test2.jpg").is_file() && r.juego().join("bossespng.png").is_file());
}
