use crate::{ProtoError, Result};

/// Límite por campo variable (bytes/str) y por payload de envelope.
pub const MAX_FIELD: usize = 16 * 1024 * 1024;

pub fn put_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Devuelve (valor, bytes consumidos). Rechaza codificaciones de más de 10 bytes o con desbordamiento.
pub fn get_varint(b: &[u8]) -> Result<(u64, usize)> {
    let mut v: u64 = 0;
    for (i, &byte) in b.iter().enumerate().take(10) {
        let bits = (byte & 0x7F) as u64;
        if i == 9 && bits > 1 { return Err(ProtoError::Varint); }
        v |= bits << (7 * i);
        if byte & 0x80 == 0 { return Ok((v, i + 1)); }
    }
    Err(if b.len() >= 10 { ProtoError::Varint } else { ProtoError::Truncated })
}

pub fn zigzag(v: i64) -> u64 { ((v << 1) ^ (v >> 63)) as u64 }
pub fn unzigzag(v: u64) -> i64 { ((v >> 1) as i64) ^ -((v & 1) as i64) }

pub fn crc32(b: &[u8]) -> u32 { crc32fast::hash(b) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varint_roundtrip_edges() {
        for v in [0u64, 1, 127, 128, 300, 16383, 16384, u32::MAX as u64, u64::MAX] {
            let mut b = Vec::new();
            put_varint(v, &mut b);
            assert_eq!(get_varint(&b).unwrap(), (v, b.len()));
        }
        assert_eq!(get_varint(&[0x80]), Err(ProtoError::Truncated));
        assert_eq!(get_varint(&[0xFF; 11]), Err(ProtoError::Varint));
        let mut over = vec![0xFF; 9];
        over.push(0x02); // 10º byte con bits > 1 desborda u64
        assert_eq!(get_varint(&over), Err(ProtoError::Varint));
    }
    #[test]
    fn zigzag_roundtrip() {
        for v in [0i64, -1, 1, i64::MIN, i64::MAX, -12345] { assert_eq!(unzigzag(zigzag(v)), v); }
        assert_eq!(zigzag(-1), 1);
    }
    #[test]
    fn crc_known() { assert_eq!(crc32(b"123456789"), 0xCBF4_3926); }
}
