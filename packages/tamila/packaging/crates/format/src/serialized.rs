use crate::{ChunkRef, Codec, Entry, EntryKind, FormatError, Footer, Header, Index, Limits, FOOTER_LEN, FOOTER_MAGIC, HEADER_LEN, MAGIC, VERSION};
use tamila_b3::Hash;

/// Escritor little-endian.
#[derive(Default)]
pub struct ByteWriter(pub Vec<u8>);
impl ByteWriter {
    pub fn new() -> Self { Self::default() }
    pub fn u8(&mut self, v: u8) { self.0.push(v) }
    pub fn u16(&mut self, v: u16) { self.0.extend_from_slice(&v.to_le_bytes()) }
    pub fn u32(&mut self, v: u32) { self.0.extend_from_slice(&v.to_le_bytes()) }
    pub fn u64(&mut self, v: u64) { self.0.extend_from_slice(&v.to_le_bytes()) }
    pub fn hash(&mut self, h: &Hash) { self.0.extend_from_slice(h.as_bytes()) }
    pub fn str(&mut self, s: &str) { self.u32(s.len() as u32); self.0.extend_from_slice(s.as_bytes()) }
    pub fn into_inner(self) -> Vec<u8> { self.0 }
}

/// Lector little-endian con comprobación de límites: nunca entra en pánico.
pub struct ByteReader<'a> {
    b: &'a [u8],
    pos: usize,
}
impl<'a> ByteReader<'a> {
    pub fn new(b: &'a [u8]) -> Self { Self { b, pos: 0 } }
    pub fn remaining(&self) -> usize { self.b.len() - self.pos }
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        if self.remaining() < n { return Err(FormatError::Truncated); }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn u8(&mut self) -> Result<u8, FormatError> { Ok(self.take(1)?[0]) }
    pub fn u16(&mut self) -> Result<u16, FormatError> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    pub fn u32(&mut self) -> Result<u32, FormatError> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    pub fn u64(&mut self) -> Result<u64, FormatError> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    pub fn hash(&mut self) -> Result<Hash, FormatError> { Ok(Hash::from_bytes(self.take(32)?.try_into().unwrap())) }
    pub fn str(&mut self, max: usize) -> Result<String, FormatError> {
        let n = self.u32()? as usize;
        if n > max { return Err(FormatError::TooLarge("string")); }
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| FormatError::Utf8)
    }
}

pub(crate) fn encode_header(h: &Header) -> [u8; HEADER_LEN as usize] {
    let mut o = [0u8; HEADER_LEN as usize];
    o[..4].copy_from_slice(&MAGIC);
    o[4..6].copy_from_slice(&h.version.to_le_bytes());
    o[6..8].copy_from_slice(&h.flags.to_le_bytes());
    o
}
pub(crate) fn decode_header(b: &[u8]) -> Result<Header, FormatError> {
    if b.len() < HEADER_LEN as usize { return Err(FormatError::Truncated); }
    if b[..4] != MAGIC { return Err(FormatError::BadMagic); }
    let version = u16::from_le_bytes([b[4], b[5]]);
    if version != VERSION { return Err(FormatError::UnsupportedVersion(version)); }
    Ok(Header { version, flags: u16::from_le_bytes([b[6], b[7]]) })
}

pub(crate) fn encode_footer(f: &Footer) -> [u8; FOOTER_LEN as usize] {
    let mut w = ByteWriter::new();
    w.u64(f.index_offset);
    w.u64(f.index_len);
    w.hash(&f.index_hash);
    w.u32(f.flags);
    w.u16(f.version);
    w.0.extend_from_slice(&[0u8; 6]);
    w.0.extend_from_slice(&FOOTER_MAGIC);
    w.0.try_into().expect("footer de 64 bytes")
}
pub(crate) fn decode_footer(b: &[u8]) -> Result<Footer, FormatError> {
    if b.len() < FOOTER_LEN as usize { return Err(FormatError::Truncated); }
    let b = &b[b.len() - FOOTER_LEN as usize..];
    if b[60..] != FOOTER_MAGIC { return Err(FormatError::BadMagic); }
    let mut r = ByteReader::new(b);
    let f = Footer { index_offset: r.u64()?, index_len: r.u64()?, index_hash: r.hash()?, flags: r.u32()?, version: r.u16()? };
    if f.version != VERSION { return Err(FormatError::UnsupportedVersion(f.version)); }
    Ok(f)
}

pub(crate) fn encode_index(idx: &Index) -> Vec<u8> {
    let mut w = ByteWriter::new();
    w.u32(idx.entries.len() as u32);
    for e in &idx.entries {
        w.str(&e.path);
        w.u8(e.kind as u8);
        w.u32(e.mode);
        w.u64(e.mtime);
        w.u64(e.size);
        w.hash(&e.content_hash);
        w.u32(e.chunks.len() as u32);
        for c in &e.chunks {
            w.u64(c.offset);
            w.u32(c.stored_len);
            w.u32(c.raw_len);
            w.u8(c.codec as u8);
            w.hash(&c.hash);
        }
    }
    w.into_inner()
}

pub(crate) fn decode_index(bytes: &[u8], limits: &Limits) -> Result<Index, FormatError> {
    let mut r = ByteReader::new(bytes);
    let n = r.u32()? as usize;
    if n > limits.max_entries { return Err(FormatError::TooLarge("entries")); }
    let mut entries = Vec::with_capacity(n.min(4096));
    for _ in 0..n {
        let path = r.str(limits.max_path_len)?;
        let kind = EntryKind::from_u8(r.u8()?)?;
        let mode = r.u32()?;
        let mtime = r.u64()?;
        let size = r.u64()?;
        let content_hash = r.hash()?;
        let nc = r.u32()? as usize;
        if nc > limits.max_chunks_per_entry { return Err(FormatError::TooLarge("chunks")); }
        let mut chunks = Vec::with_capacity(nc.min(1024));
        for _ in 0..nc {
            chunks.push(ChunkRef {
                offset: r.u64()?,
                stored_len: r.u32()?,
                raw_len: r.u32()?,
                codec: Codec::from_u8(r.u8()?)?,
                hash: r.hash()?,
            });
        }
        entries.push(Entry { path, kind, mode, mtime, size, content_hash, chunks });
    }
    if r.remaining() != 0 { return Err(FormatError::TrailingBytes); }
    Ok(Index { entries })
}
