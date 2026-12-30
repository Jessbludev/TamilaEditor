use crate::{Error, Result};
use tamila_format::Codec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecPolicy {
    /// Sin compresión.
    Store,
    /// Siempre zstd con el nivel dado.
    Zstd(i32),
    /// zstd, pero guarda sin comprimir si no reduce el tamaño (assets ya comprimidos: png, ogg…).
    Auto(i32),
}
impl Default for CodecPolicy {
    fn default() -> Self { CodecPolicy::Auto(3) }
}

pub fn compress(policy: CodecPolicy, raw: &[u8]) -> Result<(Codec, Vec<u8>)> {
    let z = |lvl| zstd::bulk::compress(raw, lvl).map_err(|e| Error::Compression(e.to_string()));
    match policy {
        CodecPolicy::Store => Ok((Codec::Store, raw.to_vec())),
        CodecPolicy::Zstd(l) => Ok((Codec::Zstd, z(l)?)),
        CodecPolicy::Auto(l) => {
            let c = z(l)?;
            if c.len() < raw.len() { Ok((Codec::Zstd, c)) } else { Ok((Codec::Store, raw.to_vec())) }
        }
    }
}

/// Descomprime exigiendo exactamente `raw_len` bytes (nunca reserva más de `raw_len`).
pub fn decompress(codec: Codec, stored: &[u8], raw_len: u32) -> Result<Vec<u8>> {
    let out = match codec {
        Codec::Store => stored.to_vec(),
        Codec::Zstd => zstd::bulk::decompress(stored, raw_len as usize).map_err(|e| Error::Compression(e.to_string()))?,
    };
    if out.len() != raw_len as usize {
        return Err(Error::Integrity(format!("tamaño descomprimido {} != {}", out.len(), raw_len)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_all_policies() {
        let data: Vec<u8> = b"tamila ".iter().cycle().take(50_000).copied().collect();
        for p in [CodecPolicy::Store, CodecPolicy::Zstd(1), CodecPolicy::Auto(3)] {
            let (c, s) = compress(p, &data).unwrap();
            assert_eq!(decompress(c, &s, data.len() as u32).unwrap(), data);
        }
        assert_eq!(compress(CodecPolicy::Auto(3), &data).unwrap().0, Codec::Zstd);
    }
    #[test]
    fn auto_keeps_incompressible_raw() {
        let mut x = 0x1234_5678u32;
        let noise: Vec<u8> = (0..4096).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
        assert_eq!(compress(CodecPolicy::Auto(3), &noise).unwrap().0, Codec::Store);
    }
    #[test]
    fn rejects_wrong_declared_size() {
        let (c, s) = compress(CodecPolicy::Zstd(3), &[1u8; 1000]).unwrap();
        assert!(decompress(c, &s, 10).is_err());
        assert!(decompress(c, &s, 2000).is_err());
    }
}
