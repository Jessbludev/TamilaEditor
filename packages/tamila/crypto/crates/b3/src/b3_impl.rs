use std::{fmt, fs::File, io, path::Path, str::FromStr};

pub const HASH_LEN: usize = 32;
pub const KEY_LEN: usize = 32;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HashParseError {
    #[error("longitud hex inválida: se esperaban 64 caracteres, hay {0}")]
    Length(usize),
    #[error("carácter hex inválido")]
    Char,
}

/// Hash de 32 bytes. La igualdad es en tiempo constante.
#[derive(Clone, Copy, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Hash([u8; HASH_LEN]);

impl PartialEq for Hash {
    fn eq(&self, other: &Self) -> bool {
        blake3::Hash::from_bytes(self.0) == blake3::Hash::from_bytes(other.0)
    }
}

impl Hash {
    pub const ZERO: Hash = Hash([0; HASH_LEN]);
    pub const fn from_bytes(b: [u8; HASH_LEN]) -> Self { Hash(b) }
    pub const fn as_bytes(&self) -> &[u8; HASH_LEN] { &self.0 }
    pub fn to_hex(&self) -> String { blake3::Hash::from_bytes(self.0).to_hex().to_string() }
    pub fn from_hex(s: &str) -> Result<Self, HashParseError> {
        if s.len() != HASH_LEN * 2 { return Err(HashParseError::Length(s.len())); }
        blake3::Hash::from_hex(s).map(|h| Hash(*h.as_bytes())).map_err(|_| HashParseError::Char)
    }
    /// Prefijo hex corto para logs/UI.
    pub fn short(&self) -> String { self.to_hex()[..12].to_string() }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.to_hex()) }
}
impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Hash({})", self.short()) }
}
impl FromStr for Hash {
    type Err = HashParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> { Hash::from_hex(s) }
}
impl From<[u8; HASH_LEN]> for Hash {
    fn from(b: [u8; HASH_LEN]) -> Self { Hash(b) }
}
impl AsRef<[u8]> for Hash {
    fn as_ref(&self) -> &[u8] { &self.0 }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Hash {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { s.serialize_str(&self.to_hex()) }
}
#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Hash {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Hash::from_hex(&s).map_err(serde::de::Error::custom)
    }
}

/// Hash de un bloque en memoria.
pub fn hash(data: &[u8]) -> Hash { Hash(*blake3::hash(data).as_bytes()) }

pub fn keyed_hash(key: &[u8; KEY_LEN], data: &[u8]) -> Hash { Hash(*blake3::keyed_hash(key, data).as_bytes()) }

/// Deriva una clave de 32 bytes a partir de un contexto (string fijo y único por uso) y material.
pub fn derive_key(context: &str, material: &[u8]) -> [u8; KEY_LEN] { blake3::derive_key(context, material) }

pub fn hash_reader<R: io::Read>(mut r: R) -> io::Result<Hash> {
    let mut h = Hasher::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

pub fn hash_file(path: impl AsRef<Path>) -> io::Result<Hash> { hash_reader(File::open(path)?) }

/// Hasher incremental.
#[derive(Clone, Default)]
pub struct Hasher(blake3::Hasher);

impl Hasher {
    pub fn new() -> Self { Hasher(blake3::Hasher::new()) }
    pub fn new_keyed(key: &[u8; KEY_LEN]) -> Self { Hasher(blake3::Hasher::new_keyed(key)) }
    pub fn new_derive_key(context: &str) -> Self { Hasher(blake3::Hasher::new_derive_key(context)) }
    pub fn update(&mut self, data: &[u8]) -> &mut Self { self.0.update(data); self }
    pub fn finalize(&self) -> Hash { Hash(*self.0.finalize().as_bytes()) }
    /// Salida extensible (XOF) de longitud arbitraria.
    pub fn finalize_xof(&self, out: &mut [u8]) { self.0.finalize_xof().fill(out); }
    pub fn reset(&mut self) -> &mut Self { self.0.reset(); self }
}

impl io::Write for Hasher {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.0.update(buf); Ok(buf.len()) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vector_empty() {
        assert_eq!(hash(b"").to_hex(), "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262");
    }
    #[test]
    fn incremental_equals_oneshot() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        let mut h = Hasher::new();
        for c in data.chunks(777) { h.update(c); }
        assert_eq!(h.finalize(), hash(&data));
        assert_eq!(hash_reader(&data[..]).unwrap(), hash(&data));
    }
    #[test]
    fn hex_roundtrip_and_errors() {
        let h = hash(b"tamila");
        assert_eq!(Hash::from_hex(&h.to_hex()).unwrap(), h);
        assert_eq!("abc".parse::<Hash>(), Err(HashParseError::Length(3)));
        assert_eq!(Hash::from_hex(&"zz".repeat(32)), Err(HashParseError::Char));
    }
    #[test]
    fn keyed_and_derived_differ() {
        let k = derive_key("tamila test 2026", b"material");
        assert_ne!(keyed_hash(&k, b"x"), hash(b"x"));
        assert_ne!(derive_key("a", b"m"), derive_key("b", b"m"));
    }
}
