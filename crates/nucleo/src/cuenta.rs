//! La cuenta de Minecraft. Se entra en la página de Microsoft: aquí nunca pasa
//! la contraseña. Lo que se guarda va cifrado por Windows y solo lo abre el
//! mismo usuario en la misma PC.

use crate::{descarga::Red, escribe_seguro, Rutas};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Registrada en Azure y aprobada por Mojang. No es secreta.
const APP: &str = "4724749e-acc0-4b5a-8253-5d9c580a08ba";
const PERMISOS: &str = "XboxLive.signin offline_access";
/// Una sesión de Minecraft dura 24 horas. Se renueva antes, para que no se
/// acabe a media partida.
const FRESCA: u64 = 6 * 3600;

/// Direcciones de los servicios. Solo cambian en las pruebas.
#[derive(Clone, Debug)]
pub struct Servicios {
    pub microsoft: String,
    pub xbox: String,
    pub xsts: String,
    pub minecraft: String,
}

impl Default for Servicios {
    fn default() -> Self {
        Self {
            microsoft: "https://login.microsoftonline.com/consumers/oauth2/v2.0".into(),
            xbox: "https://user.auth.xboxlive.com".into(),
            xsts: "https://xsts.auth.xboxlive.com".into(),
            minecraft: "https://api.minecraftservices.com".into(),
        }
    }
}

/// Sin `Debug`: nunca debe acabar en un mensaje ni en un registro.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Cuenta {
    pub nombre: String,
    pub uuid: String,
    /// Con esto se piden sesiones nuevas sin volver a entrar.
    renovar: String,
    pub sesion: String,
    /// Segundos desde 1970.
    desde: u64,
    hasta: u64,
}

/// Lo que el jugador escribe en la página de Microsoft.
pub struct Codigo {
    pub codigo: String,
    pub pagina: String,
    secreto: String,
    cada: u64,
    dura: u64,
}

/// Hay que volver a entrar: la contraseña cambió o pasó mucho tiempo.
#[derive(Debug)]
pub struct Vencida;
impl std::fmt::Display for Vencida {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Tu sesión venció. Toca Jugar para entrar otra vez.")
    }
}
impl std::error::Error for Vencida {}

fn ahora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn ruta(r: &Rutas) -> PathBuf {
    r.base.join("cuenta.dat")
}

impl Cuenta {
    pub fn lee(r: &Rutas) -> Option<Self> {
        serde_json::from_slice(&caja::abre(&std::fs::read(ruta(r)).ok()?)?).ok()
    }
    fn guarda(&self, r: &Rutas) -> Result<()> {
        escribe_seguro(&ruta(r), &caja::cierra(&serde_json::to_vec(self)?)?)
    }
    /// La quita de esta PC.
    pub fn olvida(r: &Rutas) -> Result<()> {
        match std::fs::remove_file(ruta(r)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn texto(v: &Value, k: &str) -> Result<String> {
    v[k].as_str().map(Into::into).ok_or_else(|| anyhow!("La respuesta llegó incompleta. Intenta otra vez."))
}

pub fn pide_codigo(red: &Red, s: &Servicios) -> Result<Codigo> {
    let (n, v) = red.formulario(&format!("{}/devicecode", s.microsoft), &[("client_id", APP), ("scope", PERMISOS)])?;
    if n != 200 {
        bail!("Microsoft no respondió bien ({n}). Intenta otra vez en unos minutos.");
    }
    let codigo = texto(&v, "user_code")?;
    if !codigo.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("Microsoft mandó un código que no entiendo.");
    }
    Ok(Codigo {
        // Sin el código en la dirección: Microsoft lo rechaza con "The
        // application is a first party application".
        pagina: texto(&v, "verification_uri")?,
        codigo,
        secreto: texto(&v, "device_code")?,
        cada: v["interval"].as_u64().unwrap_or(5),
        dura: v["expires_in"].as_u64().unwrap_or(900),
    })
}

/// Espera a que el jugador entre en la página y guarda la cuenta.
pub fn entra(red: &Red, s: &Servicios, c: &Codigo, r: &Rutas, alto: &AtomicBool) -> Result<Cuenta> {
    let (empezo, mut cada) = (Instant::now(), c.cada);
    loop {
        // A pedazos, para que cancelar responda rápido.
        let espera = Instant::now();
        while espera.elapsed() < Duration::from_secs(cada) {
            if alto.load(Ordering::Relaxed) {
                bail!("Pausado.");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if empezo.elapsed().as_secs() > c.dura {
            bail!("El código venció. Toca Jugar para sacar otro.");
        }
        let datos = [
            ("client_id", APP),
            ("device_code", &c.secreto),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        // Un corte de internet no tira el intento: el código sigue sirviendo.
        let Ok((n, v)) = red.formulario(&format!("{}/token", s.microsoft), &datos) else { continue };
        if n == 200 {
            return abre_sesion(red, s, &v, None, r);
        }
        match v["error"].as_str().unwrap_or("") {
            "authorization_pending" => {}
            "slow_down" => cada += 5,
            "authorization_declined" | "access_denied" => bail!("No diste permiso en la página. Toca Jugar para intentarlo otra vez."),
            "expired_token" | "bad_verification_code" => bail!("El código venció. Toca Jugar para sacar otro."),
            _ if n >= 500 => {}
            _ => bail!("Microsoft no dejó entrar ({n}). Intenta otra vez."),
        }
    }
}

/// Deja la sesión lista para jugar. Sin internet sirve la de antes mientras no
/// se acabe. Con `Vencida` hay que entrar otra vez.
pub fn renueva(red: &Red, s: &Servicios, c: Cuenta, r: &Rutas) -> Result<Cuenta> {
    let t = ahora();
    if t >= c.desde && t - c.desde < FRESCA && t < c.hasta {
        return Ok(c);
    }
    let nueva = (|| {
        let datos =
            [("client_id", APP), ("scope", PERMISOS), ("grant_type", "refresh_token"), ("refresh_token", &c.renovar)];
        let (n, v) = red.formulario(&format!("{}/token", s.microsoft), &datos)?;
        match n {
            200 => abre_sesion(red, s, &v, Some(&c.renovar), r),
            _ if matches!(v["error"].as_str(), Some("invalid_grant" | "interaction_required")) => Err(Vencida.into()),
            _ => bail!("Microsoft no respondió bien ({n}). Intenta otra vez en unos minutos."),
        }
    })();
    match nueva {
        Err(e) if e.is::<Vencida>() => {
            Cuenta::olvida(r)?;
            Err(e)
        }
        Err(_) if t >= c.desde && t + 3600 < c.hasta => Ok(c),
        x => x,
    }
}

/// Microsoft, Xbox y Minecraft: cada uno da el pase para el siguiente.
fn abre_sesion(red: &Red, s: &Servicios, ms: &Value, antes: Option<&str>, r: &Rutas) -> Result<Cuenta> {
    let (n, v) = red.json(
        &format!("{}/user/authenticate", s.xbox),
        &json!({
            "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com",
                            "RpsTicket": format!("d={}", texto(ms, "access_token")?) },
            "RelyingParty": "http://auth.xboxlive.com", "TokenType": "JWT",
        }),
    )?;
    if n != 200 {
        bail!("Xbox no respondió bien ({n}). Intenta otra vez en unos minutos.");
    }
    let (n, v) = red.json(
        &format!("{}/xsts/authorize", s.xsts),
        &json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [texto(&v, "Token")?] },
            "RelyingParty": "rp://api.minecraftservices.com/", "TokenType": "JWT",
        }),
    )?;
    if n != 200 {
        bail!("{}", por_xbox(n, v["XErr"].as_u64()));
    }
    let uhs = texto(&v["DisplayClaims"]["xui"][0], "uhs")?;
    let desde = ahora();
    let (n, v) = red.json(
        &format!("{}/authentication/login_with_xbox", s.minecraft),
        &json!({ "identityToken": format!("XBL3.0 x={uhs};{}", texto(&v, "Token")?) }),
    )?;
    match n {
        200 => {}
        429 => bail!("Minecraft pide esperar: hubo muchos intentos seguidos. Prueba en unos minutos."),
        _ => bail!("Minecraft no dejó entrar ({n}). Intenta otra vez en unos minutos."),
    }
    let sesion = texto(&v, "access_token")?;
    let hasta = desde + v["expires_in"].as_u64().unwrap_or(86_400);

    // Sin el juego comprado, o sin Game Pass, no se abre.
    let (n, v) = red.con_sesion(&format!("{}/entitlements/license?requestId={}", s.minecraft, al_azar()), &sesion)?;
    if n != 200 {
        bail!("No pude comprobar que tu cuenta tiene Minecraft ({n}). Intenta otra vez en unos minutos.");
    }
    let tiene = v["items"].as_array().is_some_and(|i| {
        i.iter().any(|x| matches!(x["name"].as_str(), Some("game_minecraft" | "product_minecraft")))
    });
    if !tiene {
        bail!("Esa cuenta no tiene Minecraft: Java Edition. Entra con la cuenta con la que lo compraste.");
    }
    let (n, v) = red.con_sesion(&format!("{}/minecraft/profile", s.minecraft), &sesion)?;
    match n {
        200 => {}
        404 => bail!("Tu cuenta todavía no tiene nombre de jugador. Entra a minecraft.net, elige uno y vuelve."),
        _ => bail!("Minecraft no me dio tu perfil ({n}). Intenta otra vez en unos minutos."),
    }
    let c = Cuenta {
        nombre: texto(&v, "name")?,
        uuid: texto(&v, "id")?,
        renovar: ms["refresh_token"].as_str().or(antes).context("Microsoft no dejó guardar la sesión.")?.into(),
        sesion,
        desde,
        hasta,
    };
    c.guarda(r)?;
    Ok(c)
}

fn por_xbox(n: u16, e: Option<u64>) -> String {
    match e {
        Some(2148916233) => "Tu cuenta no tiene perfil de Xbox. Entra una vez a xbox.com, créalo y vuelve.".into(),
        Some(2148916235) => "Xbox no está disponible en el país de tu cuenta.".into(),
        Some(2148916236 | 2148916237) => "Xbox pide verificar tu edad. Entra a xbox.com, hazlo y vuelve.".into(),
        Some(2148916238) => "Es una cuenta de menor de edad: un adulto tiene que agregarla a su familia de Microsoft.".into(),
        _ => format!("Xbox no dejó entrar ({n}). Intenta otra vez en unos minutos."),
    }
}

fn al_azar() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    let h = crate::descarga::hex(&b);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
}

/// Cifra con la clave del usuario de Windows (DPAPI).
#[cfg(windows)]
mod caja {
    use std::ffi::c_void;
    #[repr(C)]
    struct Bloque {
        n: u32,
        p: *mut u8,
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(e: *const Bloque, d: *const u16, x: *const Bloque, r: *const c_void, p: *const c_void, f: u32, s: *mut Bloque) -> i32;
        fn CryptUnprotectData(e: *const Bloque, d: *mut *mut u16, x: *const Bloque, r: *const c_void, p: *const c_void, f: u32, s: *mut Bloque) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(p: *mut c_void) -> *mut c_void;
    }
    const SIN_PREGUNTAR: u32 = 1;

    fn pasa(d: &[u8], cierra: bool) -> Option<Vec<u8>> {
        use std::ptr::{null, null_mut};
        let e = Bloque { n: d.len().try_into().ok()?, p: d.as_ptr() as *mut u8 };
        let mut s = Bloque { n: 0, p: null_mut() };
        // SAFETY: `e` apunta a `d`, que Windows solo lee. Si sale bien, `s`
        // apunta a `n` bytes que hay que copiar y soltar con LocalFree.
        unsafe {
            let ok = if cierra {
                CryptProtectData(&e, null(), null(), null(), null(), SIN_PREGUNTAR, &mut s)
            } else {
                CryptUnprotectData(&e, null_mut(), null(), null(), null(), SIN_PREGUNTAR, &mut s)
            };
            if ok == 0 || s.p.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(s.p, s.n as usize).to_vec();
            LocalFree(s.p.cast());
            Some(v)
        }
    }
    pub fn cierra(d: &[u8]) -> anyhow::Result<Vec<u8>> {
        pasa(d, true).ok_or_else(|| anyhow::anyhow!("Windows no pudo guardar tu cuenta de forma segura."))
    }
    pub fn abre(d: &[u8]) -> Option<Vec<u8>> {
        pasa(d, false)
    }
}

/// Fuera de Windows solo se desarrolla: no se cifra.
#[cfg(not(windows))]
mod caja {
    pub fn cierra(d: &[u8]) -> anyhow::Result<Vec<u8>> {
        Ok(d.to_vec())
    }
    pub fn abre(d: &[u8]) -> Option<Vec<u8>> {
        Some(d.to_vec())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_cuenta_se_guarda_cerrada_y_se_olvida() {
        let d = tempfile::tempdir().unwrap();
        let r = Rutas::nuevas(d.path());
        let c = Cuenta { nombre: "Rata".into(), uuid: "a1".into(), renovar: "secreto-largo".into(), sesion: "s".into(), desde: 1, hasta: 2 };
        assert!(Cuenta::lee(&r).is_none());
        c.guarda(&r).unwrap();
        assert!(Cuenta::lee(&r).unwrap() == c);
        let crudo = std::fs::read(ruta(&r)).unwrap();
        assert_eq!(cfg!(windows), !crudo.windows(13).any(|w| w == b"secreto-largo"));
        // Dañada o de otra PC: se pide entrar otra vez.
        std::fs::write(ruta(&r), b"basura").unwrap();
        assert!(Cuenta::lee(&r).is_none());
        Cuenta::olvida(&r).unwrap();
        Cuenta::olvida(&r).unwrap();
    }

    #[test]
    fn el_identificador_tiene_forma_de_uuid() {
        let u = al_azar();
        assert_eq!(u.len(), 36);
        assert_eq!(u.split('-').map(str::len).collect::<Vec<_>>(), [8, 4, 4, 4, 12]);
        assert_ne!(u, al_azar());
    }
}
