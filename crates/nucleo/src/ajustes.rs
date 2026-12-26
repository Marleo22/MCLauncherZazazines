//! Lo que el jugador elige.

use crate::Rutas;
use serde::{Deserialize, Serialize};

pub const MEMORIA_MIN: u32 = 4;
pub const MEMORIA_MAX: u32 = 10;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ajustes {
    pub memoria_gb: u32,
    pub cerrar_al_jugar: bool,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self { memoria_gb: recomendada(memoria_total_gb()), cerrar_al_jugar: true }
    }
}

impl Ajustes {
    pub fn lee(r: &Rutas) -> Self {
        let mut a: Self = std::fs::read(r.ajustes())
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        a.memoria_gb = a.memoria_gb.clamp(MEMORIA_MIN, MEMORIA_MAX);
        a
    }
    pub fn guarda(&self, r: &Rutas) -> anyhow::Result<()> {
        crate::escribe_seguro(&r.ajustes(), &serde_json::to_vec_pretty(self)?)
    }
}

pub fn memoria_total_gb() -> u32 {
    let mut s = sysinfo::System::new();
    s.refresh_memory();
    // Windows reporta un poco menos que lo instalado (15.7 en una de 16).
    (s.total_memory() as f64 / (1u64 << 30) as f64).ceil() as u32
}

/// Suficiente para el modpack sin dejar a Windows sin memoria.
pub fn recomendada(total: u32) -> u32 {
    match total {
        0..=8 => 4,
        9..=12 => 5,
        13..=16 => 6,
        _ => 8,
    }
}

pub fn consejo(elegida: u32, total: u32) -> &'static str {
    if elegida + 3 > total {
        "Es casi toda la memoria de tu PC. El juego puede trabarse."
    } else if elegida < 6 && total > 12 {
        "Puede quedarse corto con tantos mods."
    } else if elegida > recomendada(total) {
        "Es más de lo recomendado para tu PC. Súbelo solo si te falta memoria."
    } else {
        "Buen punto para tu PC. Deja memoria libre para Windows."
    }
}
