use std::io;
use tamila_vcs_core::StoreError;

pub const HEADER_LEN: usize = 12;
const MAGIC: [u8; 2] = *b"TO";
const VERSION: u8 = 1;
pub const MAX_OBJECT: u64 = 256 << 20;
/// Por debajo de este tamaño comprimir no compensa.
const MIN_COMPRESS: usize = 128;
const SAMPLE: usize = 64 * 1024;
/// Si el LZ4 de la muestra ahorra menos de un 5 %, el dato se considera incompresible.
const INCOMPRESSIBLE_RATIO: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Codec { Raw = 0, Lz4 = 1, Zstd = 2 }

impl Codec {
    pub fn from_u8(v: u8) -> Option<Self> { match v { 0 => Some(Codec::Raw), 1 => Some(Codec::Lz4), 2 => Some(Codec::Zstd), _ => None } }
}

/// Hot = en RAM (caché decodificada, no persistente); Warm = acceso barato (raw/LZ4); Cold = denso (Zstd).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier { Hot, Warm, Cold }
impl Tier {
    pub fn of(c: Codec) -> Tier { if c == Codec::Zstd { Tier::Cold } else { Tier::Warm } }
}

fn precompressed_magic(d: &[u8]) -> bool {
    const MAGICS: &[&[u8]] = &[
        b"\x89PNG", b"\xFF\xD8\xFF", b"\xABKTX 20\xBB\r\n\x1A\n", b"OggS", b"PK\x03\x04", b"\x1F\x8B", b"\x28\xB5\x2F\xFD",
        b"ID3", b"fLaC", b"7z\xBC\xAF", b"\x1A\x45\xDF\xA3", b"GIF8", b"BZh", b"\xFD7zXZ",
    ];
    MAGICS.iter().any(|m| d.starts_with(m)) || (d.len() > 12 && &d[..4] == b"RIFF" && &d[8..12] == b"WEBP")
}

/// Elige el codec de ingest. Devuelve el payload ya comprimido si procede (evita comprimir dos veces).
pub fn choose_codec(data: &[u8]) -> (Codec, Option<Vec<u8>>) {
    if data.len() < MIN_COMPRESS || precompressed_magic(data) { return (Codec::Raw, None); }
    let sample = &data[..data.len().min(SAMPLE)];
    if lz4_flex::block::compress(sample).len() as f64 > sample.len() as f64 * INCOMPRESSIBLE_RATIO { return (Codec::Raw, None); }
    let full = lz4_flex::block::compress(data);
    if full.len() as f64 > data.len() as f64 * INCOMPRESSIBLE_RATIO { (Codec::Raw, None) } else { (Codec::Lz4, Some(full)) }
}

pub fn zstd_compress(data: &[u8], level: i32) -> io::Result<Vec<u8>> { zstd::bulk::compress(data, level) }

pub fn encode_frame(codec: Codec, raw_len: usize, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER_LEN + payload.len());
    v.extend_from_slice(&MAGIC);
    v.push(VERSION);
    v.push(codec as u8);
    v.extend_from_slice(&(raw_len as u64).to_le_bytes());
    v.extend_from_slice(payload);
    v
}

pub struct Frame<'a> { pub codec: Codec, pub raw_len: u64, pub payload: &'a [u8] }

pub fn parse_frame(b: &[u8]) -> Option<Frame<'_>> {
    if b.len() < HEADER_LEN || b[..2] != MAGIC || b[2] != VERSION { return None; }
    let raw_len = u64::from_le_bytes(b[4..12].try_into().unwrap());
    if raw_len > MAX_OBJECT { return None; }
    Some(Frame { codec: Codec::from_u8(b[3])?, raw_len, payload: &b[HEADER_LEN..] })
}

/// Descomprime el payload exigiendo exactamente `raw_len` bytes.
pub fn decode_payload(f: &Frame<'_>) -> Result<Vec<u8>, StoreError> {
    let bad = || StoreError::Other("payload inválido".into());
    let out = match f.codec {
        Codec::Raw => f.payload.to_vec(),
        Codec::Lz4 => lz4_flex::block::decompress(f.payload, f.raw_len as usize).map_err(|_| bad())?,
        Codec::Zstd => zstd::bulk::decompress(f.payload, f.raw_len as usize).map_err(|_| bad())?,
    };
    if out.len() as u64 != f.raw_len { return Err(bad()); }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize) -> Vec<u8> { let mut x = 0x1234_5678u32; (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x >> 8) as u8 }).collect() }

    #[test]
    fn codec_selection() {
        let text = "tamila editor ".repeat(1000).into_bytes();
        let (c, payload) = choose_codec(&text);
        assert_eq!(c, Codec::Lz4);
        assert!(payload.unwrap().len() < text.len() / 4);
        assert_eq!(choose_codec(&noise(50_000)).0, Codec::Raw, "alta entropía");
        assert_eq!(choose_codec(&[b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 5000]].concat()).0, Codec::Raw, "PNG por magic aunque el cuerpo sea comprimible");
        assert_eq!(choose_codec(b"corto").0, Codec::Raw);
        assert_eq!(choose_codec(&[b"\xABKTX 20\xBB\r\n\x1A\n".as_slice(), &[1u8; 4000]].concat()).0, Codec::Raw, "KTX2");
    }

    #[test]
    fn frames_roundtrip_and_reject_garbage() {
        let data = "abc".repeat(500).into_bytes();
        for (codec, payload) in [
            (Codec::Raw, data.clone()),
            (Codec::Lz4, lz4_flex::block::compress(&data)),
            (Codec::Zstd, zstd_compress(&data, 3).unwrap()),
        ] {
            let f = encode_frame(codec, data.len(), &payload);
            let parsed = parse_frame(&f).unwrap();
            assert_eq!((parsed.codec, parsed.raw_len), (codec, data.len() as u64));
            assert_eq!(decode_payload(&parsed).unwrap(), data);
        }
        assert!(parse_frame(b"XX").is_none() && parse_frame(&[0u8; 20]).is_none());
        let mut huge = encode_frame(Codec::Raw, 0, b"");
        huge[4..12].copy_from_slice(&(MAX_OBJECT + 1).to_le_bytes());
        assert!(parse_frame(&huge).is_none(), "raw_len excesivo (bomba de descompresión)");
        let lz = encode_frame(Codec::Lz4, 10, &lz4_flex::block::compress(&data));
        assert!(decode_payload(&parse_frame(&lz).unwrap()).is_err(), "raw_len declarado incorrecto");
    }
}
