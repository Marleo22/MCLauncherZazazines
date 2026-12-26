//! Firma de las actualizaciones. Los mods son programas que corren en la PC de
//! cada amigo: solo se acepta una lista firmada con la clave de quien publica.

use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Devuelve (privada, pública) en base64.
pub fn nueva_clave() -> (String, String) {
    let k = SigningKey::generate(&mut rand_core::OsRng);
    (B64.encode(k.to_bytes()), B64.encode(k.verifying_key().to_bytes()))
}

fn treinta_y_dos(t: &str) -> Result<[u8; 32]> {
    B64.decode(t.trim())?.try_into().map_err(|_| anyhow!("La clave no mide lo que debe."))
}

pub fn publica_de(privada: &str) -> Result<String> {
    let k = SigningKey::from_bytes(&treinta_y_dos(privada)?);
    Ok(B64.encode(k.verifying_key().to_bytes()))
}

pub fn firma(privada: &str, datos: &[u8]) -> Result<String> {
    let k = SigningKey::from_bytes(&treinta_y_dos(privada)?);
    Ok(B64.encode(k.sign(datos).to_bytes()))
}

pub fn verifica(publica: &str, datos: &[u8], firma: &str) -> Result<()> {
    let k = VerifyingKey::from_bytes(&treinta_y_dos(publica)?)?;
    let Ok(bytes) = B64.decode(firma.trim()) else { bail!("La firma no se puede leer.") };
    let f = Signature::from_slice(&bytes)?;
    k.verify_strict(datos, &f)
        .map_err(|_| anyhow!("La actualización no está firmada por zazazines. No la instalé."))
}
