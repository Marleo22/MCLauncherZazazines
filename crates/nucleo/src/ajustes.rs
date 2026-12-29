//! Lo que el jugador elige.

use crate::{
    equipo::{Equipo, Nivel},
    Rutas,
};
use serde::{Deserialize, Serialize};

pub const MEMORIA_MIN: u32 = 4;
/// Lo que recomienda el autor de Bosses World en CurseForge (11520 MB).
pub const MEMORIA_PIDE: u32 = 11;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ajustes {
    pub memoria_gb: u32,
    pub cerrar_al_jugar: bool,
    pub graficos: Nivel,
    /// Abrir Minecraft sin pasar por el launcher oficial.
    pub directo: bool,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self { memoria_gb: recomendada(memoria_total_gb()), cerrar_al_jugar: true, graficos: Equipo::mira().nivel(), directo: true }
    }
}

impl Ajustes {
    pub fn lee(r: &Rutas) -> Self {
        let mut a: Self = std::fs::read(r.ajustes())
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        a.memoria_gb = a.memoria_gb.clamp(MEMORIA_MIN, tope(memoria_total_gb()));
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

/// Nunca toda la de la PC: sin memoria libre, Windows se traba.
pub fn tope(total: u32) -> u32 {
    total.saturating_sub(2).clamp(MEMORIA_MIN, 16)
}

/// Lo que pide el modpack, dejando 5 GB para Windows y lo demás.
pub fn recomendada(total: u32) -> u32 {
    total.saturating_sub(5).clamp(MEMORIA_MIN, MEMORIA_PIDE)
}

pub fn consejo(elegida: u32, total: u32) -> String {
    let r = recomendada(total);
    let que = if elegida == r && r < 8 {
        "Es lo mejor para tu PC, aunque el juego puede ir justo."
    } else if elegida == r {
        "Es lo recomendado para tu PC."
    } else if elegida + 4 > total {
        "Es demasiado: Windows se queda sin memoria y todo se puede trabar."
    } else if elegida > r {
        "Es más de lo recomendado. No hará que vaya más rápido."
    } else {
        "Es menos de lo recomendado. Puede trabarse o cerrarse."
    };
    format!("Tu PC tiene {total} GB y el modpack pide {MEMORIA_PIDE}. {que}")
}

#[cfg(test)]
mod pruebas {
    use super::*;
    #[test]
    fn memoria_segun_la_pc() {
        for (total, r, t) in [(4, 4, 4), (8, 4, 6), (12, 7, 10), (16, 11, 14), (32, 11, 16)] {
            assert_eq!((recomendada(total), tope(total)), (r, t), "{total} GB");
            assert!(consejo(r, total).contains("para tu PC"));
        }
        assert!(consejo(14, 16).contains("demasiado"));
        assert!(consejo(6, 16).contains("menos"));
    }
}
