//! HMF1: formato humanoide compilado. glTF es la fuente; HMF1 es lo que cargan editor y motor.
pub mod anim;
pub mod export;
pub mod import;
pub mod ktx2;
pub mod vertex;

use std::collections::HashMap;

pub const MAGIC: [u8; 4] = *b"HMF1";
pub const VERSION: u16 = 1;
const HEADER: usize = 64;
const ENTRY: usize = 32;
const ALIGN: usize = 64;
const MAX_CHUNKS: usize = 4096;
const MAX_RAW: u64 = 256 << 20;
const MAX_TOTAL_RAW: u64 = 1 << 30;

pub const RAW: u16 = 0;
pub const ZSTD: u16 = 1;
/// Versión del chunk opcional `COLR` (va en `flags`). Los lectores que no lo
/// conocen lo ignoran, por eso la versión del contenedor no cambia.
pub const COLR_RGBA8: u16 = 1;

#[derive(Debug)]
pub struct Error(pub String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;
pub(crate) fn err<T>(m: impl Into<String>) -> Result<T> { Err(Error(m.into())) }

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub id: [u8; 4],
    /// Metadato del chunk (en TEX: 1 = PNG, 2 = JPEG).
    pub flags: u16,
    pub data: Vec<u8>,
}

/// Serializa. Chunks idénticos comparten bytes en disco.
pub fn write(chunks: &[Chunk]) -> Result<Vec<u8>> {
    if chunks.len() > MAX_CHUNKS { return err("demasiados chunks"); }
    let mut out = vec![0u8; HEADER + ENTRY * chunks.len()];
    let mut seen: HashMap<blake3::Hash, (u16, u64, u64)> = HashMap::new();
    let mut total = 0u64;
    for (i, c) in chunks.iter().enumerate() {
        let raw = c.data.len() as u64;
        total += raw;
        if raw > MAX_RAW || total > MAX_TOTAL_RAW { return err("chunk o total demasiado grande"); }
        let key = blake3::hash(&c.data);
        let (codec, off, len) = match seen.get(&key) {
            Some(&v) => v,
            None => {
                let z = zstd::bulk::compress(&c.data, 19).map_err(|e| Error(e.to_string()))?;
                let (codec, bytes) = if z.len() < c.data.len() { (ZSTD, z) } else { (RAW, c.data.clone()) };
                out.resize(out.len().next_multiple_of(ALIGN), 0);
                let v = (codec, out.len() as u64, bytes.len() as u64);
                out.extend_from_slice(&bytes);
                seen.insert(key, v);
                v
            }
        };
        let e = &mut out[HEADER + i * ENTRY..][..ENTRY];
        e[0..4].copy_from_slice(&c.id);
        e[4..6].copy_from_slice(&codec.to_le_bytes());
        e[6..8].copy_from_slice(&c.flags.to_le_bytes());
        e[8..16].copy_from_slice(&off.to_le_bytes());
        e[16..24].copy_from_slice(&len.to_le_bytes());
        e[24..32].copy_from_slice(&raw.to_le_bytes());
    }
    let len = out.len() as u64;
    out[0..4].copy_from_slice(&MAGIC);
    out[4..6].copy_from_slice(&VERSION.to_le_bytes());
    out[8..12].copy_from_slice(&(chunks.len() as u32).to_le_bytes());
    out[12..16].copy_from_slice(&(HEADER as u32).to_le_bytes());
    out[16..24].copy_from_slice(&len.to_le_bytes());
    let hash = blake3::hash(&out[HEADER..]);
    out[32..64].copy_from_slice(hash.as_bytes());
    Ok(out)
}

/// Lee validando todo: el archivo se trata como entrada no confiable.
pub fn read(b: &[u8]) -> Result<Vec<Chunk>> {
    if b.len() < HEADER || b[0..4] != MAGIC { return err("no es HMF1"); }
    let u16_at = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap());
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    if u16_at(4) != VERSION { return err("versión no soportada"); }
    if u64_at(16) != b.len() as u64 { return err("longitud no coincide"); }
    if blake3::hash(&b[HEADER..]).as_bytes() != &b[32..64] { return err("hash no coincide"); }
    let n = u32_at(8) as usize;
    if n > MAX_CHUNKS || u32_at(12) as usize != HEADER { return err("directorio inválido"); }
    let data_start = HEADER + n * ENTRY;
    if data_start > b.len() { return err("directorio truncado"); }
    let mut total = 0u64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let e = HEADER + i * ENTRY;
        let (codec, off, len, raw) = (u16_at(e + 4), u64_at(e + 8), u64_at(e + 16), u64_at(e + 24));
        total = total.saturating_add(raw);
        if raw > MAX_RAW || total > MAX_TOTAL_RAW { return err("chunk o total demasiado grande"); }
        let end = off.checked_add(len).filter(|&end| off >= data_start as u64 && end <= b.len() as u64);
        let Some(end) = end else { return err("chunk fuera de rango") };
        let src = &b[off as usize..end as usize];
        let data = match codec {
            RAW => src.to_vec(),
            ZSTD => zstd::bulk::decompress(src, raw as usize).map_err(|e| Error(e.to_string()))?,
            _ => return err("codec desconocido"),
        };
        if data.len() as u64 != raw { return err("tamaño descomprimido no coincide"); }
        out.push(Chunk { id: b[e..e + 4].try_into().unwrap(), flags: u16_at(e + 6), data });
    }
    Ok(out)
}
