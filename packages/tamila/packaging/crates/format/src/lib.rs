//! Formato `.tpk` (v1)
//!
//! ```text
//! [Header 8B] [chunk]* [Index] [Footer 64B]
//! ```
//! El índice va al final para poder escribir en streaming sin `Seek`.
//! Los offsets de `ChunkRef` son absolutos desde el inicio del archivo.
mod malformate;
mod serialized;

pub use malformate::{validate_index, validate_path, FormatError, Limits};
pub use serialized::{ByteReader, ByteWriter};
use tamila_b3::Hash;

pub const MAGIC: [u8; 4] = *b"TMPK";
pub const FOOTER_MAGIC: [u8; 4] = *b"KPMT";
pub const VERSION: u16 = 1;
pub const HEADER_LEN: u64 = 8;
pub const FOOTER_LEN: u64 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Codec {
    Store = 0,
    Zstd = 1,
}
impl Codec {
    pub fn from_u8(v: u8) -> Result<Self, FormatError> {
        match v {
            0 => Ok(Codec::Store),
            1 => Ok(Codec::Zstd),
            x => Err(FormatError::UnknownCodec(x)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EntryKind {
    File = 0,
    Dir = 1,
}
impl EntryKind {
    pub fn from_u8(v: u8) -> Result<Self, FormatError> {
        match v {
            0 => Ok(EntryKind::File),
            1 => Ok(EntryKind::Dir),
            x => Err(FormatError::UnknownKind(x)),
        }
    }
}

/// Referencia a un chunk almacenado. `hash` es el BLAKE3 de los bytes SIN comprimir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkRef {
    pub offset: u64,
    pub stored_len: u32,
    pub raw_len: u32,
    pub codec: Codec,
    pub hash: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Ruta relativa, separador `/`, sin `..` ni componentes vacíos.
    pub path: String,
    pub kind: EntryKind,
    pub mode: u32,
    pub mtime: u64,
    pub size: u64,
    /// BLAKE3 del contenido completo del archivo (ZERO para directorios).
    pub content_hash: Hash,
    pub chunks: Vec<ChunkRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    pub entries: Vec<Entry>,
}

impl Index {
    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries.binary_search_by(|e| e.path.as_str().cmp(path)).ok().map(|i| &self.entries[i])
    }
    pub fn encode(&self) -> Vec<u8> { serialized::encode_index(self) }
    pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Self, FormatError> { serialized::decode_index(bytes, limits) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: u16,
    pub flags: u16,
}
impl Header {
    pub fn new() -> Self { Self { version: VERSION, flags: 0 } }
    pub fn encode(&self) -> [u8; HEADER_LEN as usize] { serialized::encode_header(self) }
    pub fn decode(b: &[u8]) -> Result<Self, FormatError> { serialized::decode_header(b) }
}
impl Default for Header {
    fn default() -> Self { Self::new() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footer {
    pub index_offset: u64,
    pub index_len: u64,
    pub index_hash: Hash,
    pub flags: u32,
    pub version: u16,
}
impl Footer {
    pub fn encode(&self) -> [u8; FOOTER_LEN as usize] { serialized::encode_footer(self) }
    pub fn decode(b: &[u8]) -> Result<Self, FormatError> { serialized::decode_footer(b) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tamila_b3::hash;

    pub fn sample_index() -> Index {
        let c = ChunkRef { offset: 8, stored_len: 10, raw_len: 20, codec: Codec::Zstd, hash: hash(b"x") };
        Index {
            entries: vec![
                Entry { path: "a".into(), kind: EntryKind::Dir, mode: 0o755, mtime: 0, size: 0, content_hash: Hash::ZERO, chunks: vec![] },
                Entry { path: "a/b.txt".into(), kind: EntryKind::File, mode: 0o644, mtime: 5, size: 20, content_hash: hash(b"y"), chunks: vec![c] },
            ],
        }
    }

    #[test]
    fn index_roundtrip() {
        let idx = sample_index();
        let back = Index::decode(&idx.encode(), &Limits::default()).unwrap();
        assert_eq!(idx, back);
        assert!(back.find("a/b.txt").is_some());
        assert!(back.find("zzz").is_none());
    }
    #[test]
    fn header_footer_roundtrip() {
        let h = Header::new();
        assert_eq!(Header::decode(&h.encode()).unwrap(), h);
        let f = Footer { index_offset: 99, index_len: 7, index_hash: hash(b"i"), flags: 0, version: VERSION };
        assert_eq!(Footer::decode(&f.encode()).unwrap(), f);
    }
    #[test]
    fn rejects_bad_magic_and_truncation() {
        assert!(matches!(Header::decode(b"XXXX\x01\0\0\0"), Err(FormatError::BadMagic)));
        assert!(matches!(Header::decode(b"TMP"), Err(FormatError::Truncated)));
        let enc = sample_index().encode();
        assert!(matches!(Index::decode(&enc[..enc.len() - 3], &Limits::default()), Err(FormatError::Truncated)));
    }
    #[test]
    fn validation_catches_malformed() {
        let l = Limits::default();
        let mut idx = sample_index();
        assert!(validate_index(&idx, 4096, &l).is_ok());
        // chunk fuera de la región de datos
        assert!(matches!(validate_index(&idx, 10, &l), Err(FormatError::ChunkOutOfBounds { .. })));
        // suma de chunks != size
        idx.entries[1].size = 21;
        assert!(matches!(validate_index(&idx, 4096, &l), Err(FormatError::SizeMismatch { .. })));
        idx.entries[1].size = 20;
        // duplicado / desorden
        let dup = idx.entries[1].clone();
        idx.entries.push(dup);
        assert!(matches!(validate_index(&idx, 4096, &l), Err(FormatError::NotSorted(_))));
        for bad in ["/abs", "a/../b", "a//b", "a\\b", "", "a/", "./a", "a\0b"] {
            assert!(validate_path(bad).is_err(), "{bad:?}");
        }
        assert!(validate_path("ok/dir/file.bin").is_ok());
    }
}
