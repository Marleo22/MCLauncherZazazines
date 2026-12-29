//! Instala y abre Minecraft de verdad, sin el launcher oficial. Baja cerca de
//! 800 MB: solo se corre en GitHub.
//! ZAZA_LISTA: la lista publicada. ZAZA_PC: carpeta para dejar todo.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use zaza_nucleo::{ajustes::Ajustes, cuenta::Cuenta, descarga::Red, directo, equipo::Nivel, instalar::*, manifiesto::Manifiesto, partida, Rutas};

struct Dice(Instant);
impl Aviso for Dice {
    fn etapa(&self, e: Etapa, total: u64) {
        println!("{:>4} s  {e:?} {total}", self.0.elapsed().as_secs());
    }
    fn avance(&self, _: i64) {}
}

#[test]
#[ignore]
fn abre_de_verdad() {
    let pc = PathBuf::from(std::env::var("ZAZA_PC").unwrap());
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var("ZAZA_LISTA").unwrap()).unwrap()).unwrap();
    let mut m: Manifiesto = serde_json::from_str(v["datos"].as_str().unwrap()).unwrap();
    // Solo Forge: los mods del modpack no son lo que se prueba aquí.
    m.archivos.clear();
    m.base = None;
    let motor = Motor {
        rutas: Rutas::nuevas(pc.join("Zaza launcher")),
        minecraft: pc.join("Ro aming/.minecraft"),
        carpetas: vec![],
        red: Red::default(),
        url: String::new(),
        publica: String::new(),
    };
    let a = Ajustes { memoria_gb: 4, cerrar_al_jugar: true, graficos: Nivel::Completo, directo: true };
    let (alto, dice) = (AtomicBool::new(false), Dice(Instant::now()));
    assert!(!motor.al_dia(&m, true).unwrap().0);
    assert!(matches!(motor.actualiza(&m, &a, false, &alto, &dice).unwrap(), Fin::Listo));
    assert!(motor.al_dia(&m, true).unwrap().0);

    // Un archivo que se borra se nota y vuelve.
    let cliente = motor.minecraft.join("versions/1.20.1/1.20.1.jar");
    std::fs::remove_file(&cliente).unwrap();
    assert!(!motor.al_dia(&m, true).unwrap().0);
    motor.actualiza(&m, &a, false, &alto, &dice).unwrap();
    assert!(cliente.is_file());

    // Con una sesión inventada llega al menú, pero no entra a ningún servidor.
    let c: Cuenta = serde_json::from_value(serde_json::json!({
        "nombre": "Prueba", "uuid": "00000000000040008000000000000001", "renovar": "", "sesion": "0", "desde": 0, "hasta": 0,
    }))
    .unwrap();
    let mut hijo = directo::abre(&motor.minecraft, &m, &motor.rutas, &a, &c, &motor.java_listo(&m).unwrap()).unwrap();
    let pid = hijo.id();
    let empezo = Instant::now();
    let juego = motor.rutas.juego();
    let vigia = std::thread::spawn(move || {
        let mut se_vio = false;
        let no_abrio = partida::espera(&juego, &[], Some(pid), || {
            println!("Se ve la ventana a los {} s", empezo.elapsed().as_secs());
            se_vio = true;
        });
        (se_vio, no_abrio)
    });
    let registro = motor.rutas.juego().join("logs/latest.log");
    let mut llego = false;
    while empezo.elapsed() < Duration::from_secs(300) && hijo.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_secs(2));
        let t = std::fs::read(&registro).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        // Lo último que carga antes del menú.
        if t.contains("mob_effects.png-atlas") {
            llego = true;
            // Para que la captura agarre el menú.
            std::thread::sleep(Duration::from_secs(40));
            break;
        }
    }
    let vivo = hijo.try_wait().unwrap().is_none();
    let _ = hijo.kill();
    let _ = hijo.wait();
    let (se_vio, no_abrio) = vigia.join().unwrap();
    let t = std::fs::read(&registro).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    println!("{}", t.lines().rev().take(25).collect::<Vec<_>>().join("\n"));
    assert!(llego && vivo, "Minecraft no llegó al menú");
    if cfg!(windows) {
        assert!(se_vio && !no_abrio);
    }
}
