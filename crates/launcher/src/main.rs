#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use serde::Deserialize;
use slint::{winit_030::WinitWindowAccessor, ComponentHandle, ModelRc, VecModel};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use zaza_nucleo::{
    ajustes::{consejo, memoria_total_gb, recomendada, tope, Ajustes, MEMORIA_MIN},
    cuenta::{self, Cuenta, Servicios, Vencida},
    descarga::Red,
    directo,
    equipo::{Equipo, Nivel},
    fallos::{self, Arreglo, Contexto, Fallo},
    graficos,
    instalar::{Aviso, Etapa, Fin, Motor},
    manifiesto::{Archivo, Manifiesto, Origen},
    oficial, partida, propio, sincroniza, Rutas,
};

mod escena;

slint::include_modules!();

#[derive(Deserialize)]
struct Configuracion {
    url: String,
    clave_publica: String,
}

fn configuracion() -> Result<Configuracion> {
    // Solo en desarrollo: probar contra un servidor local.
    #[cfg(debug_assertions)]
    if let Ok(p) = std::env::var("ZAZA_CONFIG") {
        return Ok(serde_json::from_slice(&std::fs::read(p)?)?);
    }
    Ok(serde_json::from_str(include_str!("../../../configuracion.json"))?)
}

struct Todo {
    motor: Motor,
    ajustes: Mutex<Ajustes>,
    equipo: Equipo,
    lista: Mutex<Option<Manifiesto>>,
    fallo: Mutex<Option<Fallo>>,
    alto: AtomicBool,
    ocupado: AtomicBool,
    ventana: slint::Weak<Ventana>,
    /// El jugador ya tocó "Bajar los N": las páginas se abren una tras otra.
    guiando: AtomicBool,
    /// Cambia para que el vigilante anterior termine.
    vigia: AtomicUsize,
    servicios: Servicios,
    /// Al entrar con la cuenta, prefirió el launcher oficial.
    mejor_oficial: AtomicBool,
}

/// Con esto se abre el launcher nuevo después de cambiarse.
const CAMBIADO: &str = "--cambiado";
/// Tocaron "Actualizar launcher" para jugar: el nuevo sigue sin otro clic. Los
/// de antes de 0.4.0 no lo mandan, porque se cambian sin que nadie toque nada.
const SIGUE: &str = "--sigue";

fn main() -> Result<()> {
    let ventana = Ventana::new()?;
    ventana.set_version_launcher(env!("CARGO_PKG_VERSION").into());
    let r = prepara(&ventana);
    // El candado vive mientras el launcher esté abierto.
    let _candado = match r {
        Ok(c) => c,
        Err(e) => {
            ventana.set_mensaje(format!("{e:#}").into());
            ventana.set_estado(Estado::Error);
            ventana.set_boton_error("Cerrar".into());
            ventana.on_principal(|| {
                let _ = slint::quit_event_loop();
            });
            None
        }
    };
    ventana.show()?;
    ajusta_a_la_pantalla(&ventana);
    let _anima = escena::anima(&ventana);
    slint::run_event_loop()?;
    Ok(())
}

fn prepara(v: &Ventana) -> Result<Option<std::fs::File>> {
    let d = v.as_weak();
    v.on_cerrar(|| {
        let _ = slint::quit_event_loop();
    });
    v.on_minimizar({
        let d = d.clone();
        move || {
            if let Some(v) = d.upgrade() {
                v.window().set_minimized(true);
            }
        }
    });
    v.on_mover({
        let d = d.clone();
        move || {
            if let Some(v) = d.upgrade() {
                v.window().with_winit_window(|w| w.drag_window().ok());
            }
        }
    });

    let rutas = Rutas::del_usuario()?;
    std::fs::create_dir_all(&rutas.base)?;
    let candado = std::fs::File::create(rutas.base.join("abierto"))?;
    // Al cambiarse, el anterior tarda un momento en cerrarse.
    let cambiado = std::env::args().any(|a| a == CAMBIADO);
    let mut intentos = if cambiado { 100 } else { 1 };
    while candado.try_lock().is_err() {
        intentos -= 1;
        if intentos == 0 {
            anyhow::bail!("El launcher ya está abierto en otra ventana.");
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if let Ok(exe) = std::env::current_exe() {
        std::thread::spawn(move || propio::limpia(&exe));
    }
    let c = configuracion()?;
    let ajustes = Ajustes::lee(&rutas);
    let t = Arc::new(Todo {
        motor: Motor {
            rutas,
            minecraft: oficial::carpeta_minecraft()?,
            carpetas: sincroniza::carpetas_de_la_pc(),
            red: Red::default(),
            url: c.url,
            publica: c.clave_publica,
        },
        ajustes: Mutex::new(ajustes),
        equipo: Equipo::mira(),
        lista: Mutex::new(None),
        fallo: Mutex::new(None),
        alto: AtomicBool::new(false),
        ocupado: AtomicBool::new(false),
        ventana: d,
        guiando: AtomicBool::new(false),
        vigia: AtomicUsize::new(0),
        servicios: Servicios::default(),
        mejor_oficial: AtomicBool::new(false),
    });
    let guardados = t.ajustes.lock().unwrap().clone();
    v.set_cuenta(Cuenta::lee(&t.motor.rutas).map(|c| c.nombre).unwrap_or_default().into());
    pinta_borrador(v, &t, guardados);

    v.on_principal({
        let t = t.clone();
        move || {
            let Some(v) = t.ventana.upgrade() else { return };
            match (v.get_estado(), t.lista.lock().unwrap().is_some()) {
                (Estado::Listo, _) => juega(&t),
                (Estado::Launcher, _) => renueva(&t),
                // El vigilante abre la página en su próxima vuelta.
                (Estado::Faltan, _) => t.guiando.store(true, Relaxed),
                (_, true) => actualiza(&t, false),
                _ => revisa(&t),
            }
        }
    });
    v.on_reparar({
        let t = t.clone();
        move || {
            if t.lista.lock().unwrap().is_some() {
                actualiza(&t, true)
            } else {
                revisa(&t)
            }
        }
    });
    v.on_pausar({
        let t = t.clone();
        move || t.alto.store(true, Relaxed)
    });
    v.on_abrir(|p| {
        if zaza_nucleo::manifiesto::revisa_url(&p).is_ok() {
            let _ = open::that_detached(p.as_str());
        }
    });
    // Lo que se ve en Ajustes es un borrador hasta tocar "Guardar cambios".
    v.on_elige_memoria({
        let t = t.clone();
        move |g| {
            let Some(v) = t.ventana.upgrade() else { return };
            let g = (g.max(0) as u32).clamp(MEMORIA_MIN, tope(memoria_total_gb()));
            pinta_borrador(&v, &t, Ajustes { memoria_gb: g, ..borrador(&v) });
        }
    });
    v.on_cambia_cerrar({
        let t = t.clone();
        move || {
            let Some(v) = t.ventana.upgrade() else { return };
            let a = borrador(&v);
            pinta_borrador(&v, &t, Ajustes { cerrar_al_jugar: !a.cerrar_al_jugar, ..a });
        }
    });
    v.on_elige_graficos({
        let t = t.clone();
        move |n| {
            let Some(v) = t.ventana.upgrade() else { return };
            pinta_borrador(&v, &t, Ajustes { graficos: NIVELES[n.clamp(0, 2) as usize], ..borrador(&v) });
        }
    });
    v.on_cambia_directo({
        let t = t.clone();
        move || {
            let Some(v) = t.ventana.upgrade() else { return };
            let a = borrador(&v);
            pinta_borrador(&v, &t, Ajustes { directo: !a.directo, ..a });
        }
    });
    v.on_salir_cuenta({
        let t = t.clone();
        move || {
            let Some(v) = t.ventana.upgrade() else { return };
            match Cuenta::olvida(&t.motor.rutas) {
                Ok(()) => v.set_cuenta("".into()),
                Err(e) => {
                    v.set_aviso_ajustes(format!("No se pudo quitar la cuenta: {e}").into());
                    v.set_aviso_malo(true);
                }
            }
        }
    });
    v.on_usar_oficial({
        let t = t.clone();
        move || {
            t.mejor_oficial.store(true, Relaxed);
            t.alto.store(true, Relaxed);
        }
    });
    v.on_guardar({
        let t = t.clone();
        move || {
            let antes = t.ajustes.lock().unwrap().directo;
            guarda_ajustes(&t);
            // Abrir directo pide archivos que quizá falten.
            if t.ajustes.lock().unwrap().directo != antes {
                revisa(&t);
            }
        }
    });
    v.on_ver_fallo({
        let t = t.clone();
        move || {
            let Some(v) = t.ventana.upgrade() else { return };
            // Sin un aviso pendiente, lo abrieron desde Ajustes.
            let f = t.fallo.lock().unwrap().clone().filter(|_| v.get_hay_fallo());
            let f = f.unwrap_or_else(|| con_contexto(&t, |c| fallos::revisa(c)));
            pinta_fallo(&v, &t, f, true);
        }
    });
    v.on_arreglar({
        let t = t.clone();
        move || arregla(&t)
    });
    v.on_reporte({
        let t = t.clone();
        move || reporta(&t)
    });
    revisa(&t);
    Ok(Some(candado))
}

/// En el orden de los botones.
const NIVELES: [Nivel; 3] = [Nivel::Ligero, Nivel::Equilibrado, Nivel::Completo];

fn borrador(v: &Ventana) -> Ajustes {
    Ajustes {
        memoria_gb: v.get_memoria() as u32,
        cerrar_al_jugar: v.get_cerrar_al_jugar(),
        graficos: NIVELES[v.get_graficos().clamp(0, 2) as usize],
        directo: v.get_directo(),
    }
}

fn pinta_borrador(v: &Ventana, t: &Todo, a: Ajustes) {
    let total = memoria_total_gb();
    v.set_memoria(a.memoria_gb as i32);
    v.set_memoria_tope(tope(total) as i32);
    v.set_memoria_recomendada(recomendada(total) as i32);
    v.set_consejo(consejo(a.memoria_gb, total).into());
    v.set_cerrar_al_jugar(a.cerrar_al_jugar);
    v.set_directo(a.directo);
    let cual = |n| NIVELES.iter().position(|x| *x == n).unwrap_or(2) as i32;
    v.set_graficos(cual(a.graficos));
    v.set_graficos_recomendados(cual(t.equipo.nivel()));
    let que = match a.graficos {
        Nivel::Ligero => "Ve menos lejos y quita shaders, sombras y nubes. Es lo que más ayuda si va lento.",
        Nivel::Equilibrado => "Quita los shaders y baja un poco la distancia. Lo demás se ve igual.",
        Nivel::Completo => "No cambia nada: se ve como lo tengas en Minecraft.",
    };
    v.set_consejo_graficos(format!("{} {que}", t.equipo.describe()).into());
    v.set_sin_guardar(a != *t.ajustes.lock().unwrap());
    v.set_aviso_ajustes("".into());
    v.set_aviso_malo(false);
}

fn guarda_ajustes(t: &Todo) {
    let Some(v) = t.ventana.upgrade() else { return };
    let a = borrador(&v);
    match a.guarda(&t.motor.rutas) {
        Ok(()) => {
            *t.ajustes.lock().unwrap() = a.clone();
            pinta_borrador(&v, t, a);
            v.set_aviso_ajustes("Guardado. Se usa la próxima vez que toques Jugar.".into());
        }
        Err(e) => {
            v.set_aviso_ajustes(format!("No se pudo guardar: {e}").into());
            v.set_aviso_malo(true);
        }
    }
}

fn con_contexto<R>(t: &Todo, f: impl FnOnce(&Contexto) -> R) -> R {
    let (a, m) = (t.ajustes.lock().unwrap().clone(), t.lista.lock().unwrap().clone());
    f(&Contexto { rutas: &t.motor.rutas, ajustes: &a, equipo: &t.equipo, lista: m.as_ref() })
}

/// Lo deja como aviso en Inicio o, con `abre`, enseña su página.
fn pinta_fallo(v: &Ventana, t: &Todo, f: Fallo, abre: bool) {
    v.set_fallo_titulo(f.titulo.as_str().into());
    v.set_fallo_texto(f.texto.as_str().into());
    v.set_fallo_arreglo(f.arreglo.as_ref().map(Arreglo::boton).unwrap_or_default().into());
    v.set_fallo_aviso("".into());
    v.set_fallo_malo(false);
    v.set_hay_fallo(!abre);
    *t.fallo.lock().unwrap() = Some(f);
    if abre {
        let _ = fallos::visto(&t.motor.rutas);
        v.set_pantalla(2);
    }
}

fn avisa_fallo(v: &Ventana, texto: String, malo: bool) {
    v.set_fallo_aviso(texto.into());
    v.set_fallo_malo(malo);
}

fn arregla(t: &Arc<Todo>) {
    let (Some(v), Some(f)) = (t.ventana.upgrade(), t.fallo.lock().unwrap().clone()) else { return };
    let Some(que) = &f.arreglo else { return };
    if let Arreglo::Pagina(p) = que {
        let _ = open::that_detached(p);
    }
    let r = (|| {
        let mut a = t.ajustes.lock().unwrap().clone();
        match que {
            Arreglo::Memoria(g) => a.memoria_gb = *g,
            Arreglo::Ligero => a.graficos = Nivel::Ligero,
            _ => return fallos::arregla(&t.motor.rutas, &f),
        }
        a.guarda(&t.motor.rutas)?;
        *t.ajustes.lock().unwrap() = a.clone();
        pinta_borrador(&v, t, a);
        fallos::arregla(&t.motor.rutas, &f)
    })();
    match (r, que) {
        (Err(e), _) => avisa_fallo(&v, format!("{e:#}"), true),
        (Ok(()), Arreglo::Pagina(_)) => avisa_fallo(&v, "Se abrió la página en tu navegador.".into(), false),
        (Ok(()), Arreglo::Reparar) => {
            v.set_pantalla(0);
            v.invoke_reparar();
        }
        (Ok(()), _) => {
            v.set_fallo_arreglo("".into());
            avisa_fallo(&v, "Listo. Toca Volver y prueba a jugar otra vez.".into(), false);
        }
    }
}

/// Crea el reporte y abre su carpeta con el archivo ya marcado.
fn reporta(t: &Todo) {
    let (Some(v), Some(f)) = (t.ventana.upgrade(), t.fallo.lock().unwrap().clone()) else { return };
    match con_contexto(t, |c| fallos::reporte(c, &f, env!("CARGO_PKG_VERSION"))) {
        Ok(p) => {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
            }
            #[cfg(not(windows))]
            let _ = p.parent().map(open::that_detached);
            avisa_fallo(&v, "Se abrió la carpeta. Arrastra \"reporte-zazazines\" al chat para mandarlo.".into(), false);
        }
        Err(e) => avisa_fallo(&v, format!("No pude crear el reporte: {e:#}"), true),
    }
}

/// En pantallas chicas la ventana se encoge para no salirse.
fn ajusta_a_la_pantalla(v: &Ventana) {
    ajusta(v.as_weak(), 200);
}

/// La ventana de verdad tarda un poco en existir: se intenta hasta que esté.
fn ajusta(debil: slint::Weak<Ventana>, intentos: u32) {
    slint::Timer::single_shot(std::time::Duration::from_millis(10), move || {
        let Some(v) = debil.upgrade() else { return };
        let hecho = v.window().with_winit_window(|w| {
            let Some(m) = w.current_monitor().or_else(|| w.primary_monitor()) else { return };
            let (p, e) = (m.size().to_logical::<f64>(m.scale_factor()), m.position());
            let (an, al) = (1120f64.min(p.width - 24.0), 700f64.min(p.height - 72.0));
            let nuevo = slint::winit_030::winit::dpi::LogicalSize::new(an, al);
            let _ = w.request_inner_size(nuevo);
            let f = nuevo.to_physical::<i32>(m.scale_factor());
            w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(
                e.x + (m.size().width as i32 - f.width) / 2,
                e.y + ((m.size().height as i32 - f.height) / 2 - 16).max(0),
            ));
        });
        if hecho.is_none() && intentos > 0 {
            ajusta(debil, intentos - 1);
        }
    });
}

fn pinta(t: &Arc<Todo>, f: impl FnOnce(&Ventana) + Send + 'static) {
    let _ = t.ventana.upgrade_in_event_loop(move |v| f(&v));
}

/// Corre algo fuera de la ventana, de una cosa a la vez.
fn trabaja(t: &Arc<Todo>, f: impl FnOnce(&Arc<Todo>) -> Result<()> + Send + 'static) {
    if t.ocupado.swap(true, Relaxed) {
        return;
    }
    t.alto.store(false, Relaxed);
    let t = t.clone();
    std::thread::spawn(move || {
        let r = f(&t);
        t.ocupado.store(false, Relaxed);
        if let Err(e) = r {
            let pausa = t.alto.load(Relaxed);
            let m = if pausa {
                "En pausa. Lo que ya bajó se queda guardado.".to_string()
            } else {
                format!("{e:#}")
            };
            pinta(&t, move |v| {
                if v.get_animo() == Animo::Corre {
                    v.set_animo(if pausa { Animo::Duerme } else { Animo::Cae });
                }
                v.set_mensaje(m.into());
                v.set_estado(if pausa { Estado::Pendiente } else { Estado::Error });
            });
        }
    });
}

fn megas(b: u64) -> String {
    match b {
        0..=1_048_575 => format!("{} KB", b.div_ceil(1024)),
        _ => format!("{} MB", b.div_ceil(1 << 20)),
    }
}

fn revisa(t: &Arc<Todo>) {
    if let Some(v) = t.ventana.upgrade() {
        v.set_estado(Estado::Revisando);
        v.set_animo(Animo::Nada);
        v.set_mensaje("Buscando actualizaciones".into());
    }
    trabaja(t, |t| {
        let (m, en_linea) = t.motor.consulta()?;
        // Una vez por arranque: pase lo que pase, nunca se queda dando vueltas.
        let cambiado = std::env::args().any(|a| a == CAMBIADO);
        let hay = en_linea
            && !cambiado
            && std::env::current_exe().is_ok_and(|exe| propio::nuevo(&m, env!("CARGO_PKG_VERSION"), &exe).is_some());
        ensena(t, m, en_linea, hay, if cambiado { "Launcher actualizado. " } else { "" })?;
        if cambiado && std::env::args().any(|a| a == SIGUE) && !SIGUIO.swap(true, Relaxed) {
            sigue(t);
        }
        Ok(())
    });
}

static SIGUIO: AtomicBool = AtomicBool::new(false);

/// Toca el botón principal por el jugador, si lo que sigue es jugar.
fn sigue(t: &Arc<Todo>) {
    let t = t.clone();
    std::thread::spawn(move || {
        // Que alcance a leer que ya se actualizó.
        std::thread::sleep(std::time::Duration::from_millis(1500));
        pinta(&t, |v| {
            if matches!(v.get_estado(), Estado::Listo | Estado::Pendiente) && !v.get_hay_fallo() && v.get_pantalla() == 0 {
                v.invoke_principal();
            }
        });
    });
}

/// Dice cómo está el juego y qué toca hacer. Con `launcher`, primero se pide
/// actualizar el launcher.
fn ensena(t: &Arc<Todo>, m: Manifiesto, en_linea: bool, launcher: bool, antes: &str) -> Result<()> {
    let (listo, bytes) = t.motor.al_dia(&m, t.ajustes.lock().unwrap().directo)?;
    let nuevo = sincroniza::Estado::lee(&t.motor.rutas).version.is_empty();
    let mensaje = match (listo, en_linea) {
        (true, true) => "Todo al día. ¡A jugar!".to_string(),
        (true, false) => "Sin conexión con las actualizaciones. Puedes jugar con lo que tienes.".into(),
        (false, _) if nuevo => format!("Primera vez: se prepara todo el juego. Son {} de mods, más lo que falte de Minecraft.", megas(bytes)),
        (false, _) if bytes == 0 => "Hay un cambio pequeño por aplicar.".into(),
        _ => format!("Hay una actualización de {}. Solo se baja lo que cambió.", megas(bytes)),
    };
    let mut mensaje = format!("{antes}{mensaje}");
    let version = format!("{}, Minecraft {} con Forge", m.version, m.minecraft);
    let nov: Vec<Noticia> = m
        .novedades
        .iter()
        .take(3)
        .map(|n| Noticia {
            titulo: n.titulo.as_str().into(),
            texto: n.texto.as_str().into(),
            fecha: n.fecha.as_str().into(),
        })
        .collect();
    *t.lista.lock().unwrap() = Some(m);
    // Abrieron el launcher otra vez con el juego puesto.
    let jugando = listo && !oficial::Procesos::default().mira(&t.motor.rutas.juego()).juego.is_empty();
    if jugando {
        acompana(t, vec![], None, false);
    } else if let Some(f) = con_contexto(t, |c| fallos::nuevo(c)) {
        let u = t.clone();
        pinta(t, move |v| pinta_fallo(v, &u, f, false));
    }
    let estado = if jugando {
        Estado::Jugando
    } else if launcher {
        mensaje = "Hay un launcher nuevo. Toca el botón: el launcher se cierra, se abre otra vez y entra al juego solo.".into();
        Estado::Launcher
    } else if listo {
        Estado::Listo
    } else {
        Estado::Pendiente
    };
    pinta(t, move |v| {
        v.set_mensaje(mensaje.into());
        v.set_version(version.into());
        v.set_novedades(ModelRc::new(VecModel::from(nov)));
        v.set_estado(estado);
    });
    Ok(())
}

/// Pone el launcher nuevo en lugar de este, lo abre y cierra este.
fn renueva(t: &Arc<Todo>) {
    if let Some(v) = t.ventana.upgrade() {
        v.set_estado(Estado::Cambiando);
        v.set_avance(0.0);
        v.set_animo(Animo::Corre);
        v.set_mensaje("Actualizando el launcher. Se cierra y se abre otra vez: es normal.".into());
    }
    trabaja(t, |t| {
        let m = t.lista.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("Falta la lista."))?;
        let r = (|| {
            let exe = std::env::current_exe()?;
            let p = m.launcher.as_ref().ok_or_else(|| anyhow::anyhow!("Falta el launcher en la lista."))?;
            let (hecho, total) = (AtomicI64::new(0), p.remoto.tamano.max(1) as f32);
            propio::cambia(p, &exe, &t.motor.rutas, &t.motor.red, &|n| {
                let f = (hecho.fetch_add(n, Relaxed) + n) as f32 / total;
                pinta(t, move |v| v.set_avance(f.clamp(0.0, 1.0)));
            })?;
            std::process::Command::new(&exe).args([CAMBIADO, SIGUE]).spawn()?;
            Ok::<_, anyhow::Error>(())
        })();
        if let Err(e) = r {
            pinta(t, |v| v.set_animo(Animo::Nada));
            // Con el launcher de antes se puede jugar igual.
            return ensena(t, m, true, false, &format!("No pude actualizar el launcher: {e:#} "));
        }
        let _ = slint::invoke_from_event_loop(|| {
            let _ = slint::quit_event_loop();
        });
        Ok(())
    });
}

struct Pantalla {
    t: Arc<Todo>,
    hecho: AtomicI64,
    total: AtomicU64,
    ultima: Mutex<Instant>,
    /// Forge avanza por renglones: ahí no se muestran megas.
    megas: AtomicBool,
}

impl Pantalla {
    fn muestra(&self) {
        let (total, hecho) = (self.total.load(Relaxed), self.hecho.load(Relaxed).max(0) as u64);
        if total == 0 {
            return;
        }
        let hecho = hecho.min(total);
        let cuanto = if self.megas.load(Relaxed) {
            format!("{} de {}", megas(hecho), megas(total))
        } else {
            format!("{} %", hecho * 100 / total)
        };
        pinta(&self.t, move |v| {
            v.set_avance(hecho as f32 / total as f32);
            v.set_cuanto(cuanto.into());
        });
    }
}

impl Aviso for Pantalla {
    fn etapa(&self, e: Etapa, total: u64) {
        self.hecho.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.megas.store(e != Etapa::Forge, Relaxed);
        let texto = match e {
            Etapa::Revisando => "Revisando archivos",
            Etapa::Descargando => "Bajando mods",
            Etapa::Importando => "Trayendo tus controles y mapas",
            Etapa::Modpack => "Bajando configuraciones y música",
            Etapa::Cambiando => "Poniendo todo en su lugar",
            Etapa::Java => "Bajando Java 17",
            Etapa::BajandoForge => "Bajando Forge",
            Etapa::Forge => "Instalando Forge, tarda un poco",
            Etapa::Minecraft => "Bajando Minecraft",
            Etapa::Perfil => "Preparando el perfil",
        };
        let lleno = matches!(e, Etapa::Cambiando | Etapa::Perfil);
        pinta(&self.t, move |v| {
            v.set_etapa(texto.into());
            v.set_cuanto("".into());
            v.set_avance(if lleno { 1.0 } else { 0.0 });
        });
    }
    fn avance(&self, b: i64) {
        self.hecho.fetch_add(b, Relaxed);
        let mut u = self.ultima.lock().unwrap();
        let fin = self.hecho.load(Relaxed) >= self.total.load(Relaxed) as i64;
        if fin || u.elapsed().as_millis() > 80 {
            *u = Instant::now();
            self.muestra();
        }
    }
}

fn actualiza(t: &Arc<Todo>, reparar: bool) {
    t.vigia.fetch_add(1, Relaxed);
    if let Some(v) = t.ventana.upgrade() {
        v.set_estado(Estado::Trabajando);
        v.set_avance(0.0);
        v.set_hay_fallo(false);
        v.set_animo(Animo::Corre);
        v.set_mensaje("Puedes dejarlo solo. Tus controles, mapas y ajustes no se tocan.".into());
    }
    trabaja(t, move |t| {
        let m = t.lista.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("Falta la lista."))?;
        // La cuenta va primero: así después se puede dejar solo.
        if !reparar && t.ajustes.lock().unwrap().directo && Cuenta::lee(&t.motor.rutas).is_none() {
            if let Err(e) = entra(t) {
                pinta(t, |v| v.set_animo(Animo::Nada));
                return ensena(t, m, true, false, &format!("{e:#} "));
            }
            pinta(t, |v| {
                v.set_estado(Estado::Trabajando);
                v.set_animo(Animo::Corre);
                v.set_mensaje("Puedes dejarlo solo. Tus controles, mapas y ajustes no se tocan.".into());
            });
        }
        let a = t.ajustes.lock().unwrap().clone();
        let p = Pantalla {
            t: t.clone(),
            hecho: AtomicI64::new(0),
            total: AtomicU64::new(0),
            ultima: Mutex::new(Instant::now()),
            megas: AtomicBool::new(true),
        };
        match t.motor.actualiza(&m, &a, reparar, &t.alto, &p)? {
            Fin::Listo => {
                pinta(t, move |v| {
                    v.set_mensaje("Todo al día. ¡A jugar!".into());
                    v.set_animo(Animo::Come);
                    v.set_estado(if reparar { Estado::Listo } else { Estado::Abriendo });
                });
                if !reparar {
                    // Que alcance a comerse el queso antes de abrir el juego.
                    std::thread::sleep(std::time::Duration::from_millis(2300));
                    abre_el_juego(t);
                }
            }
            Fin::Faltan(f) => {
                pinta_faltan(t, &f, &f, None);
                pinta(t, move |v| {
                    v.set_mensaje("Los autores de estos mods piden bajarlos desde su página. Toca el botón y se abren uno por uno.".into());
                    v.set_animo(Animo::Nada);
                    v.set_estado(Estado::Faltan);
                });
                vigila(t, f);
            }
        }
        Ok(())
    });
}

fn pagina(a: &Archivo) -> &str {
    let (Origen::Pagina(p) | Origen::Url(p)) = &a.origen;
    p
}

fn pinta_faltan(t: &Arc<Todo>, todos: &[Archivo], quedan: &[Archivo], ahora: Option<&Archivo>) {
    let f: Vec<Falta> = todos
        .iter()
        .map(|a| Falta {
            nombre: a.ruta.rsplit('/').next().unwrap_or("").into(),
            pagina: pagina(a).into(),
            listo: !quedan.contains(a),
            ahora: ahora == Some(a),
        })
        .collect();
    let (n, guiando) = (quedan.len() as i32, ahora.is_some());
    pinta(t, move |v| {
        v.set_faltan(ModelRc::new(VecModel::from(f)));
        v.set_por_bajar(n);
        v.set_guiando(guiando);
    });
}

/// Espera a que los mods lleguen a Descargas. Abre la página del siguiente
/// solo cuando llegó el anterior, y al tenerlos todos sigue sin preguntar.
fn vigila(t: &Arc<Todo>, todos: Vec<Archivo>) {
    let turno = t.vigia.fetch_add(1, Relaxed) + 1;
    t.guiando.store(false, Relaxed);
    let t = t.clone();
    std::thread::spawn(move || {
        let mut quedan = todos.clone();
        let mut ahora: Option<Archivo> = None;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(700));
            if t.vigia.load(Relaxed) != turno {
                return;
            }
            let siguen = sincroniza::sin_llegar(&quedan, &t.motor.carpetas);
            let llego = siguen.len() != quedan.len();
            quedan = siguen;
            let Some(primero) = quedan.first() else {
                pinta_faltan(&t, &todos, &quedan, None);
                let u = t.clone();
                pinta(&t, move |_| actualiza(&u, false));
                return;
            };
            let toco = t.guiando.swap(false, Relaxed);
            let acabo = ahora.as_ref().is_some_and(|a| !quedan.contains(a));
            if toco || acabo {
                let a = ahora.take().filter(|a| quedan.contains(a)).unwrap_or(primero.clone());
                let _ = open::that_detached(sincroniza::pagina_que_baja(pagina(&a)));
                pinta(&t, |v| {
                    v.set_mensaje("Se abrió en tu navegador. Déjalo bajar: al terminar se abre el siguiente.".into())
                });
                ahora = Some(a);
            }
            if toco || acabo || llego {
                pinta_faltan(&t, &todos, &quedan, ahora.as_ref());
            }
        }
    });
}

fn juega(t: &Arc<Todo>) {
    if let Some(v) = t.ventana.upgrade() {
        v.set_estado(Estado::Abriendo);
        v.set_hay_fallo(false);
        v.set_mensaje("Abriendo Minecraft".into());
    }
    trabaja(t, |t| {
        abre_el_juego(t);
        Ok(())
    });
}

/// Enseña el código, abre la página de Microsoft y espera. Regresa `None` si
/// prefirió el launcher oficial.
fn entra(t: &Arc<Todo>) -> Result<Option<Cuenta>> {
    t.mejor_oficial.store(false, Relaxed);
    let r = (|| {
        let c = cuenta::pide_codigo(&t.motor.red, &t.servicios)?;
        let (codigo, pagina) = (c.codigo.clone(), c.pagina.clone());
        pinta(t, move |v| {
            v.set_codigo(codigo.into());
            v.set_pagina_codigo(pagina.into());
            v.set_animo(Animo::Nada);
            v.set_mensaje("Pega el código en la página que se abrió y entra con tu cuenta de Minecraft. Solo se hace una vez.".into());
            v.set_pantalla(0);
            v.set_estado(Estado::Entrando);
        });
        let _ = open::that_detached(&c.pagina);
        cuenta::entra(&t.motor.red, &t.servicios, &c, &t.motor.rutas, &t.alto)
    })();
    if t.mejor_oficial.swap(false, Relaxed) {
        t.alto.store(false, Relaxed);
        let mut a = t.ajustes.lock().unwrap().clone();
        a.directo = false;
        a.guarda(&t.motor.rutas)?;
        *t.ajustes.lock().unwrap() = a.clone();
        let u = t.clone();
        pinta(t, move |v| pinta_borrador(v, &u, a));
        return Ok(None);
    }
    if t.alto.swap(false, Relaxed) {
        anyhow::bail!("No entraste con tu cuenta.");
    }
    let c = r?;
    let nombre = c.nombre.clone();
    pinta(t, move |v| {
        v.set_cuenta(nombre.into());
        // El navegador quedó encima.
        v.window().with_winit_window(|w| w.focus_window());
    });
    Ok(Some(c))
}

/// La cuenta lista para jugar; si hace falta, se pide entrar.
fn sesion(t: &Arc<Todo>) -> Result<Option<Cuenta>> {
    let Some(c) = Cuenta::lee(&t.motor.rutas) else { return entra(t) };
    match cuenta::renueva(&t.motor.red, &t.servicios, c, &t.motor.rutas) {
        Ok(c) => Ok(Some(c)),
        Err(e) if e.is::<Vencida>() => entra(t),
        Err(e) => Err(e.context("No pude abrir tu sesión. En Ajustes puedes apagar \"Abrir Minecraft directo\" mientras tanto")),
    }
}

/// El botón dice "Jugando" hasta que se cierra Minecraft.
/// Con `mio`, el juego lo abrimos nosotros. Con `cierra`, el launcher se va
/// cuando Minecraft ya se ve: si falla antes, todavía puede avisar.
fn acompana(t: &Arc<Todo>, antes: Vec<u32>, mio: Option<u32>, cierra: bool) {
    let t = t.clone();
    std::thread::spawn(move || {
        let no_abrio = partida::espera(&t.motor.rutas.juego(), &antes, mio, || {
            if cierra {
                let _ = slint::invoke_from_event_loop(|| {
                    let _ = slint::quit_event_loop();
                });
            }
            pinta(&t, |v| v.set_mensaje("Minecraft está abierto. ¡Suerte con los jefes!".into()));
        });
        pinta(&t, |v| {
            v.set_mensaje("Todo al día. ¡A jugar!".into());
            v.set_estado(Estado::Listo);
        });
        // Java tarda un poco en terminar de escribir su reporte.
        for _ in 0..8 {
            if let Some(f) = con_contexto(&t, |c| fallos::nuevo(c)) {
                let u = t.clone();
                pinta(&t, move |v| pinta_fallo(v, &u, f, v.get_estado() == Estado::Listo));
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        if no_abrio {
            let (u, f) = (t.clone(), con_contexto(&t, |c| fallos::no_abrio(c)));
            pinta(&t, move |v| pinta_fallo(v, &u, f, v.get_estado() == Estado::Listo));
        }
    });
}

/// Si no se puede abrir, el juego sigue al día: solo se avisa y el botón
/// queda en "Jugar".
fn abre_el_juego(t: &Arc<Todo>) {
    if t.ajustes.lock().unwrap().directo {
        match abre_directo(t) {
            Ok(true) => return,
            // Prefirió el launcher oficial.
            Ok(false) => {}
            Err(e) => {
                let m = format!("{e:#}");
                pinta(t, move |v| {
                    v.set_mensaje(m.into());
                    v.set_animo(Animo::Nada);
                    v.set_estado(Estado::Listo);
                });
                return;
            }
        }
    }
    let mut antes = vec![];
    let abierto = (|| {
        let m = t.lista.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("Falta la lista."))?;
        let a = t.ajustes.lock().unwrap().clone();
        let hay = oficial::Procesos::default().mira(&t.motor.rutas.juego());
        antes = hay.juego;
        // Guarda sus perfiles al cerrarse: abierto no ve el nuestro y lo borra.
        if hay.launcher {
            anyhow::bail!("El launcher oficial de Minecraft está abierto. Ciérralo y toca Jugar otra vez.");
        }
        oficial::pon_perfil(&t.motor.minecraft, &m, &a, &t.motor.rutas, &oficial::ahora())?;
        // Minecraft escribe sus opciones al cerrarse. Si no se pudo, se juega igual.
        if antes.is_empty() {
            let _ = graficos::pon(&t.motor.rutas, a.graficos);
        }
        oficial::abre()?;
        Ok::<_, anyhow::Error>(a.cerrar_al_jugar)
    })();
    let mensaje = match abierto {
        Ok(true) => {
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
            return;
        }
        Ok(false) => {
            pinta(t, |v| {
                v.set_mensaje("Se abrió Minecraft. Elige el perfil zazazines y dale a Jugar.".into());
                v.set_estado(Estado::Jugando);
            });
            acompana(t, antes, None, false);
            return;
        }
        Err(e) => format!("{e:#}"),
    };
    pinta(t, move |v| {
        v.set_mensaje(mensaje.into());
        v.set_estado(Estado::Listo);
    });
}

/// Regresa `false` si toca usar el launcher oficial.
fn abre_directo(t: &Arc<Todo>) -> Result<bool> {
    let m = t.lista.lock().unwrap().clone().ok_or_else(|| anyhow::anyhow!("Falta la lista."))?;
    let Some(c) = sesion(t)? else { return Ok(false) };
    let (a, r) = (t.ajustes.lock().unwrap().clone(), &t.motor.rutas);
    if !oficial::Procesos::default().mira(&r.juego()).juego.is_empty() {
        anyhow::bail!("Minecraft ya está abierto. Si no lo ves, espera a que termine de cerrarse y toca Jugar otra vez.");
    }
    let java = t.motor.java_listo(&m).ok_or_else(|| anyhow::anyhow!("Falta Java. Toca Reparar archivos del juego en Ajustes."))?;
    // Si no se pudo, se juega igual.
    let _ = graficos::pon(r, a.graficos);
    let mut hijo = directo::abre(&t.motor.minecraft, &m, r, &a, &c, &java)?;
    let pid = hijo.id();
    std::thread::spawn(move || hijo.wait());
    let nombre = c.nombre;
    pinta(t, move |v| {
        v.set_animo(Animo::Nada);
        v.set_mensaje(format!("Abriendo Minecraft como {nombre}. Tarda un poco en aparecer.").into());
        v.set_estado(Estado::Jugando);
    });
    acompana(t, vec![], Some(pid), a.cerrar_al_jugar);
    Ok(true)
}
