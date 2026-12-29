//! Entrar con la cuenta, contra servicios de mentira.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use zaza_nucleo::{cuenta::*, descarga::Red, Rutas};

type Respuestas = Arc<Mutex<HashMap<String, VecDeque<(u16, String)>>>>;

struct Mesa {
    d: tempfile::TempDir,
    r: Respuestas,
    pedidos: Arc<Mutex<Vec<String>>>,
    s: Servicios,
    red: Red,
}

impl Mesa {
    fn nueva() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let u = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let (r, pedidos) = (Respuestas::default(), Arc::new(Mutex::new(vec![])));
        let (r2, p2) = (r.clone(), pedidos.clone());
        std::thread::spawn(move || {
            for mut t in l.incoming().flatten() {
                let mut b = BufReader::new(t.try_clone().unwrap());
                let (mut que, mut l, mut largo) = (String::new(), String::new(), 0);
                b.read_line(&mut que).unwrap();
                while b.read_line(&mut l).unwrap() > 2 {
                    if let Some(n) = l.to_lowercase().strip_prefix("content-length:") {
                        largo = n.trim().parse().unwrap();
                    }
                    l.clear();
                }
                let mut cuerpo = vec![0; largo];
                b.read_exact(&mut cuerpo).unwrap();
                let ruta = que.split([' ', '?']).nth(1).unwrap().to_string();
                p2.lock().unwrap().push(format!("{ruta} {}", String::from_utf8_lossy(&cuerpo)));
                let mut m = r2.lock().unwrap();
                let c = m.get_mut(&ruta);
                // La última respuesta se repite.
                let (n, x) = c.map_or((404, String::new()), |c| if c.len() > 1 { c.pop_front().unwrap() } else { c[0].clone() });
                let _ = write!(t, "HTTP/1.1 {n} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{x}", x.len());
            }
        });
        let m = Mesa {
            d: tempfile::tempdir().unwrap(),
            r,
            pedidos,
            s: Servicios { microsoft: u.clone(), xbox: u.clone(), xsts: u.clone(), minecraft: u },
            red: Red::default(),
        };
        m.pon("/devicecode", 200, r#"{"user_code":"ABCD1234","device_code":"dd","verification_uri":"https://www.microsoft.com/link","interval":0,"expires_in":60}"#);
        m.pon("/token", 400, r#"{"error":"authorization_pending"}"#);
        m.pon("/token", 200, r#"{"access_token":"ms","refresh_token":"r1"}"#);
        m.pon("/user/authenticate", 200, r#"{"Token":"xbl"}"#);
        m.pon("/xsts/authorize", 200, r#"{"Token":"xsts","DisplayClaims":{"xui":[{"uhs":"77"}]}}"#);
        m.pon("/authentication/login_with_xbox", 200, r#"{"access_token":"mc1","expires_in":86400}"#);
        m.pon("/entitlements/license", 200, r#"{"items":[{"name":"game_minecraft"}]}"#);
        m.pon("/minecraft/profile", 200, r#"{"id":"0a0b","name":"Rata"}"#);
        m
    }
    fn pon(&self, r: &str, n: u16, t: &str) {
        self.r.lock().unwrap().entry(r.into()).or_default().push_back((n, t.into()));
    }
    fn solo(&self, r: &str, n: u16, t: &str) {
        self.r.lock().unwrap().insert(r.into(), [(n, t.to_string())].into());
    }
    fn rutas(&self) -> Rutas {
        Rutas::nuevas(self.d.path())
    }
    fn entra(&self) -> anyhow::Result<Cuenta> {
        let c = pide_codigo(&self.red, &self.s)?;
        assert_eq!(c.pagina, "https://www.microsoft.com/link");
        entra(&self.red, &self.s, &c, &self.rutas(), &AtomicBool::new(false))
    }
    /// Como si la sesión guardada tuviera estas horas.
    fn envejece(&self, c: &Cuenta, horas: u64) -> Cuenta {
        let mut v = serde_json::to_value(c).unwrap();
        for k in ["desde", "hasta"] {
            v[k] = (v[k].as_u64().unwrap() - horas * 3600).into();
        }
        serde_json::from_value(v).unwrap()
    }
    fn renueva(&self, c: Cuenta) -> anyhow::Result<Cuenta> {
        renueva(&self.red, &self.s, c, &self.rutas())
    }
}

fn falla(r: anyhow::Result<Cuenta>) -> String {
    r.err().expect("debía fallar").to_string()
}

#[test]
fn entra_y_se_queda_guardada() {
    let m = Mesa::nueva();
    let c = m.entra().unwrap();
    assert_eq!((&*c.nombre, &*c.uuid, &*c.sesion), ("Rata", "0a0b", "mc1"));
    assert!(Cuenta::lee(&m.rutas()).unwrap() == c);
    let p = m.pedidos.lock().unwrap().clone();
    assert!(p.iter().any(|x| x.starts_with("/authentication") && x.contains("XBL3.0 x=77;xsts")), "{p:?}");
    assert!(p[0].contains("offline_access"));
    // Recién abierta no se pregunta nada.
    m.renueva(c).unwrap();
    assert_eq!(m.pedidos.lock().unwrap().len(), p.len());
}

#[test]
fn renueva_la_sesion_y_guarda_el_pase_nuevo() {
    let m = Mesa::nueva();
    let c = m.envejece(&m.entra().unwrap(), 8);
    m.solo("/token", 200, r#"{"access_token":"ms2","refresh_token":"r2"}"#);
    m.solo("/authentication/login_with_xbox", 200, r#"{"access_token":"mc2","expires_in":86400}"#);
    assert_eq!(m.renueva(c).unwrap().sesion, "mc2");
    let c = m.envejece(&Cuenta::lee(&m.rutas()).unwrap(), 8);
    m.renueva(c).unwrap();
    let p = m.pedidos.lock().unwrap().clone();
    let t: Vec<_> = p.iter().filter(|x| x.contains("grant_type=refresh_token")).collect();
    assert!(t[0].contains("refresh_token=r1") && t[1].contains("refresh_token=r2"), "{t:?}");
}

#[test]
fn si_falla_el_servicio_sirve_la_sesion_que_queda() {
    let m = Mesa::nueva();
    let c = m.entra().unwrap();
    m.solo("/token", 503, "");
    assert_eq!(m.renueva(m.envejece(&c, 8)).unwrap().sesion, "mc1");
    assert!(m.renueva(m.envejece(&c, 30)).is_err());
    assert!(Cuenta::lee(&m.rutas()).is_some(), "un servicio caído no borra la cuenta");
}

#[test]
fn si_vencio_pide_entrar_otra_vez() {
    let m = Mesa::nueva();
    let c = m.envejece(&m.entra().unwrap(), 8);
    m.solo("/token", 400, r#"{"error":"invalid_grant"}"#);
    assert!(m.renueva(c).err().unwrap().is::<Vencida>());
    assert!(Cuenta::lee(&m.rutas()).is_none());
}

#[test]
fn explica_por_que_no_pudo_entrar() {
    for (ruta, n, r, dice) in [
        ("/xsts/authorize", 401, r#"{"XErr":2148916233}"#, "perfil de Xbox"),
        ("/xsts/authorize", 401, r#"{"XErr":2148916238}"#, "menor de edad"),
        ("/authentication/login_with_xbox", 403, "", "no dejó entrar (403)"),
        ("/entitlements/license", 200, r#"{"items":[]}"#, "no tiene Minecraft"),
        ("/minecraft/profile", 404, "", "nombre de jugador"),
        ("/token", 400, r#"{"error":"authorization_declined"}"#, "No diste permiso"),
        ("/token", 400, r#"{"error":"expired_token"}"#, "venció"),
    ] {
        let m = Mesa::nueva();
        m.solo(ruta, n, r);
        let e = falla(m.entra());
        assert!(e.contains(dice), "{ruta}: {e}");
        assert!(Cuenta::lee(&m.rutas()).is_none());
    }
}

#[test]
fn se_puede_cancelar() {
    let m = Mesa::nueva();
    let c = pide_codigo(&m.red, &m.s).unwrap();
    m.solo("/devicecode", 200, r#"{"user_code":"ABCD1234","device_code":"dd","verification_uri":"https://www.microsoft.com/link","interval":5,"expires_in":60}"#);
    let largo = pide_codigo(&m.red, &m.s).unwrap();
    drop(c);
    assert_eq!(falla(entra(&m.red, &m.s, &largo, &m.rutas(), &AtomicBool::new(true))), "Pausado.");
}
