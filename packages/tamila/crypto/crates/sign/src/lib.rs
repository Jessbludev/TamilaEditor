//! Firmas ed25519 con separación de dominio (`context`): una firma hecha para
//! "manifest" no es válida para "pack", aunque el mensaje coincida.
use ed25519_dalek::{Signer, SigningKey as DalekSk, VerifyingKey as DalekVk};
use rand_core::OsRng;
use std::fmt;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SignError {
    #[error("hex inválido")]
    Hex,
    #[error("longitud inválida: esperados {expected} bytes, recibidos {got}")]
    Length { expected: usize, got: usize },
    #[error("clave pública inválida")]
    BadKey,
    #[error("firma inválida")]
    BadSignature,
}

const DOMAIN: &[u8] = b"tamila.sign.v1:";

fn framed(context: &str, msg: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(DOMAIN.len() + context.len() + 1 + msg.len());
    v.extend_from_slice(DOMAIN);
    v.extend_from_slice(context.as_bytes());
    v.push(0);
    v.extend_from_slice(msg);
    v
}

fn to_hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn from_hex<const N: usize>(s: &str) -> Result<[u8; N], SignError> {
    if s.len() != N * 2 { return Err(SignError::Length { expected: N, got: s.len() / 2 }); }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2).ok_or(SignError::Hex)?, 16).map_err(|_| SignError::Hex)?;
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Signature([u8; 64]);
impl Signature {
    pub fn from_bytes(b: [u8; 64]) -> Self { Self(b) }
    pub fn as_bytes(&self) -> &[u8; 64] { &self.0 }
    pub fn to_hex(&self) -> String { to_hex(&self.0) }
    pub fn from_hex(s: &str) -> Result<Self, SignError> { from_hex::<64>(s).map(Self) }
}
impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Signature({}…)", &self.to_hex()[..12]) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey([u8; 32]);
impl PublicKey {
    pub fn from_bytes(b: [u8; 32]) -> Result<Self, SignError> {
        DalekVk::from_bytes(&b).map_err(|_| SignError::BadKey)?;
        Ok(Self(b))
    }
    pub fn as_bytes(&self) -> &[u8; 32] { &self.0 }
    pub fn to_hex(&self) -> String { to_hex(&self.0) }
    pub fn from_hex(s: &str) -> Result<Self, SignError> { Self::from_bytes(from_hex::<32>(s)?) }
    /// Verificación estricta (rechaza firmas maleables).
    pub fn verify(&self, context: &str, msg: &[u8], sig: &Signature) -> Result<(), SignError> {
        let vk = DalekVk::from_bytes(&self.0).map_err(|_| SignError::BadKey)?;
        let s = ed25519_dalek::Signature::from_bytes(&sig.0);
        vk.verify_strict(&framed(context, msg), &s).map_err(|_| SignError::BadSignature)
    }
}
impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "PublicKey({}…)", &self.to_hex()[..12]) }
}

/// Clave privada; se borra de memoria al soltarse.
pub struct SigningKey(DalekSk);
impl SigningKey {
    pub fn generate() -> Self { Self(DalekSk::generate(&mut OsRng)) }
    pub fn from_seed(seed: [u8; 32]) -> Self { Self(DalekSk::from_bytes(&seed)) }
    pub fn seed(&self) -> [u8; 32] { self.0.to_bytes() }
    pub fn public(&self) -> PublicKey { PublicKey(self.0.verifying_key().to_bytes()) }
    pub fn sign(&self, context: &str, msg: &[u8]) -> Signature {
        Signature(self.0.sign(&framed(context, msg)).to_bytes())
    }
}
impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("SigningKey(<oculta>)") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_roundtrip() {
        let sk = SigningKey::generate();
        let sig = sk.sign("manifest", b"hola");
        assert!(sk.public().verify("manifest", b"hola", &sig).is_ok());
    }
    #[test]
    fn domain_separation_and_tamper() {
        let sk = SigningKey::from_seed([7; 32]);
        let sig = sk.sign("manifest", b"hola");
        assert_eq!(sk.public().verify("pack", b"hola", &sig), Err(SignError::BadSignature));
        assert_eq!(sk.public().verify("manifest", b"hola!", &sig), Err(SignError::BadSignature));
    }
    #[test]
    fn hex_roundtrip_deterministic() {
        let sk = SigningKey::from_seed([1; 32]);
        let sig = sk.sign("c", b"m");
        assert_eq!(sig, sk.sign("c", b"m"));
        assert_eq!(Signature::from_hex(&sig.to_hex()).unwrap(), sig);
        let pk = sk.public();
        assert_eq!(PublicKey::from_hex(&pk.to_hex()).unwrap(), pk);
        assert!(matches!(PublicKey::from_hex("00"), Err(SignError::Length { .. })));
    }
}
