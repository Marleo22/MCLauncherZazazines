//! Qué tan fuerte es la PC, para elegir los gráficos.

use crate::ajustes::memoria_total_gb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Nivel {
    /// PC humilde: lo más ligero que se ve bien.
    Ligero,
    Equilibrado,
    /// No se toca nada: queda como lo tenga el jugador.
    Completo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tarjeta {
    pub nombre: String,
    /// Memoria propia. Windows no siempre la dice.
    pub mb: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Equipo {
    pub ram_gb: u32,
    pub hilos: usize,
    /// La mejor que tenga, si se pudo saber.
    pub tarjeta: Option<Tarjeta>,
}

impl Equipo {
    pub fn mira() -> Self {
        Self {
            ram_gb: memoria_total_gb(),
            hilos: std::thread::available_parallelism().map_or(4, |n| n.get()),
            tarjeta: mejor(tarjetas()),
        }
    }

    pub fn nivel(&self) -> Nivel {
        let video = self.tarjeta.as_ref().map_or(Nivel::Completo, Tarjeta::nivel);
        // Con 160 mods, 8 GB de RAM ya van justos aunque la tarjeta sea buena.
        if self.ram_gb <= 8 || self.hilos <= 2 || video == Nivel::Ligero {
            Nivel::Ligero
        } else if self.ram_gb <= 12 || self.hilos <= 4 || video == Nivel::Equilibrado {
            Nivel::Equilibrado
        } else {
            Nivel::Completo
        }
    }

    pub fn describe(&self) -> String {
        match &self.tarjeta {
            Some(t) => format!("Tu PC: {} GB de RAM y {}.", self.ram_gb, t.corto()),
            None => format!("Tu PC: {} GB de RAM.", self.ram_gb),
        }
    }
}

impl Tarjeta {
    /// Va dentro del procesador y usa la RAM de la PC: es mucho más lenta.
    fn integrada(&self) -> bool {
        let n = self.nombre.to_lowercase();
        if n.contains("intel") {
            // "Intel Arc Graphics", sin número, también es integrada.
            return !(n.contains("arc") && n.chars().any(|c| c.is_ascii_digit()));
        }
        // "AMD Radeon(TM) Graphics", "Radeon Vega 8 Graphics", "Radeon 780M Graphics".
        !n.contains("nvidia") && !n.contains("geforce") && (n.ends_with("graphics") || n.contains("vega 8") || n.contains("vega 3"))
    }

    fn nivel(&self) -> Nivel {
        if self.integrada() {
            return Nivel::Ligero;
        }
        match self.mb {
            // Una de 2 GB dice 2048; una de 4, 4096.
            Some(mb) if mb < 2500 => Nivel::Ligero,
            Some(mb) if mb < 5000 => Nivel::Equilibrado,
            Some(_) => Nivel::Completo,
            None => Nivel::Equilibrado,
        }
    }

    fn corto(&self) -> String {
        self.nombre.replace("(R)", "").replace("(TM)", "").split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// Sin las que no son de verdad, como las de escritorio remoto.
fn mejor(t: Vec<Tarjeta>) -> Option<Tarjeta> {
    t.into_iter()
        .filter(|t| {
            let n = t.nombre.to_lowercase();
            ["nvidia", "geforce", "amd", "radeon", "intel"].iter().any(|m| n.contains(m))
        })
        .max_by_key(|t| (!t.integrada(), t.mb))
}

#[cfg(not(windows))]
fn tarjetas() -> Vec<Tarjeta> {
    vec![]
}

/// Los drivers de video apuntan aquí su nombre y su memoria.
#[cfg(windows)]
fn tarjetas() -> Vec<Tarjeta> {
    (0..16)
        .filter_map(|i| {
            let clave = format!(r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{i:04}");
            let letras: Vec<u16> =
                registro(&clave, "DriverDesc")?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            let nombre = String::from_utf16_lossy(&letras).trim_end_matches('\0').to_string();
            let mb = ["HardwareInformation.qwMemorySize", "HardwareInformation.MemorySize"]
                .iter()
                .filter_map(|v| registro(&clave, v))
                .filter(|b| matches!(b.len(), 4 | 8))
                .map(|b| b.iter().rev().fold(0u64, |n, x| n << 8 | *x as u64) >> 20)
                .find(|mb| *mb > 0);
            Some(Tarjeta { nombre, mb })
        })
        .collect()
}

/// Lee un valor de HKEY_LOCAL_MACHINE, tal cual.
#[cfg(windows)]
fn registro(clave: &str, valor: &str) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            raiz: isize,
            clave: *const u16,
            valor: *const u16,
            que: u32,
            tipo: *mut u32,
            datos: *mut c_void,
            bytes: *mut u32,
        ) -> i32;
    }
    const MAQUINA: isize = 0x8000_0002u32 as i32 as isize;
    const CUALQUIERA: u32 = 0xffff;
    let ancho = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (clave, valor) = (ancho(clave), ancho(valor));
    let mut b = vec![0u8; 1024];
    let mut n = b.len() as u32;
    // SAFETY: los textos terminan en cero y `n` dice cuánto cabe en `b`.
    let r = unsafe {
        RegGetValueW(MAQUINA, clave.as_ptr(), valor.as_ptr(), CUALQUIERA, std::ptr::null_mut(), b.as_mut_ptr().cast(), &mut n)
    };
    b.truncate(n as usize);
    (r == 0).then_some(b)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pc(ram_gb: u32, hilos: usize, t: &str, mb: u64) -> Nivel {
        let tarjeta = mejor(vec![
            Tarjeta { nombre: "Parsec Virtual Display Adapter".into(), mb: Some(9000) },
            Tarjeta { nombre: t.into(), mb: (mb > 0).then_some(mb) },
        ]);
        Equipo { ram_gb, hilos, tarjeta }.nivel()
    }

    #[test]
    fn elige_segun_la_pc() {
        use Nivel::*;
        for (ram, hilos, t, mb, n) in [
            (8, 8, "NVIDIA GeForce RTX 3060", 12288, Ligero),
            (16, 8, "Intel(R) UHD Graphics 620", 1024, Ligero),
            (16, 8, "Intel(R) Iris(R) Xe Graphics", 128, Ligero),
            (32, 16, "Intel(R) Arc(TM) Graphics", 2048, Ligero),
            (16, 12, "AMD Radeon(TM) Graphics", 512, Ligero),
            (32, 16, "AMD Radeon 780M Graphics", 4096, Ligero),
            (16, 8, "NVIDIA GeForce GTX 1050", 2048, Ligero),
            (16, 12, "NVIDIA GeForce GTX 1650", 4096, Equilibrado),
            (12, 12, "NVIDIA GeForce GTX 1660", 6144, Equilibrado),
            (16, 4, "AMD Radeon RX 580 Series", 8192, Equilibrado),
            (16, 12, "NVIDIA GeForce RTX 3060", 12288, Completo),
            (16, 12, "NVIDIA GeForce RTX 4060 Laptop GPU", 8188, Completo),
            (32, 16, "Intel(R) Arc(TM) A770 Graphics", 16384, Completo),
            (32, 16, "AMD Radeon RX 7600", 8176, Completo),
            // No se sabe nada de la tarjeta: decide lo demás.
            (16, 12, "Microsoft Basic Display Adapter", 0, Completo),
        ] {
            assert_eq!(pc(ram, hilos, t, mb), n, "{ram} GB, {hilos} hilos, {t}");
        }
    }

    #[test]
    fn en_una_laptop_cuenta_la_buena() {
        let t = mejor(vec![
            Tarjeta { nombre: "Intel(R) UHD Graphics".into(), mb: Some(8000) },
            Tarjeta { nombre: "NVIDIA GeForce GTX 1650".into(), mb: Some(4096) },
        ]);
        let e = Equipo { ram_gb: 16, hilos: 8, tarjeta: t };
        assert_eq!(e.describe(), "Tu PC: 16 GB de RAM y NVIDIA GeForce GTX 1650.");
        assert_eq!(e.nivel(), Nivel::Equilibrado);
    }

    #[cfg(windows)]
    #[test]
    fn lee_las_tarjetas_de_windows() {
        let t = tarjetas();
        println!("{t:?} {:?}", Equipo::mira());
        assert!(t.iter().all(|t| !t.nombre.is_empty()));
        let w = registro(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentMajorVersionNumber").unwrap();
        assert_eq!(w, 10u32.to_le_bytes());
    }
}
