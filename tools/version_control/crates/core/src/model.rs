use crate::{Hash, Result, VcsError};
use std::collections::BTreeMap;
use tamila_proto::{BufReader, BufWriter};

pub const MAX_ENTRIES: usize = 10_000_000;
const VERSION: u8 = 1;

fn bad<T>(m: impl Into<String>) -> Result<T> { Err(VcsError::Malformed(m.into())) }
fn h(r: &mut BufReader<'_>) -> Result<Hash> { Ok(Hash::from_bytes(r.raw(32).map_err(|e| VcsError::Malformed(e.to_string()))?.try_into().unwrap())) }
fn pe<T>(r: std::result::Result<T, tamila_proto::ProtoError>) -> Result<T> { r.map_err(|e| VcsError::Malformed(e.to_string())) }
fn header(r: &mut BufReader<'_>, tag: u8) -> Result<()> {
    if pe(r.u8())? != tag { return bad("tipo de objeto inesperado"); }
    if pe(r.u8())? != VERSION { return bad("versión de objeto no soportada"); }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkEntry { pub hash: Hash, pub len: u32 }

/// Un archivo: orden de chunks y tamaño total.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blob {
    pub size: u64,
    pub chunks: Vec<ChunkEntry>,
}

impl Blob {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BufWriter::new();
        w.u8(b'B').u8(VERSION).u64(self.size).varint(self.chunks.len() as u64);
        for c in &self.chunks { w.raw(c.hash.as_bytes()).u32(c.len); }
        w.into_vec()
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = BufReader::new(b);
        header(&mut r, b'B')?;
        let size = pe(r.u64())?;
        let n = pe(r.count(MAX_ENTRIES))?;
        let mut chunks = Vec::with_capacity(n.min(4096));
        let mut total = 0u64;
        for _ in 0..n {
            let c = ChunkEntry { hash: h(&mut r)?, len: pe(r.u32())? };
            total += c.len as u64;
            chunks.push(c);
        }
        pe(r.finish())?;
        if total != size { return bad(format!("blob: tamaño {size} != suma de chunks {total}")); }
        Ok(Self { size, chunks })
    }
    pub fn hash(&self) -> Hash { tamila_b3::hash(&self.encode()) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileEntry {
    pub blob: Hash,
    pub size: u64,
    /// Normalizado: 0o644 o 0o755.
    pub mode: u32,
}

/// Árbol de trabajo: solo archivos (los directorios son implícitos; los vacíos no se versionan).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Manifest {
    pub files: BTreeMap<String, FileEntry>,
}

impl Manifest {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BufWriter::new();
        w.u8(b'M').u8(VERSION).varint(self.files.len() as u64);
        for (p, e) in &self.files { w.str(p).raw(e.blob.as_bytes()).u64(e.size).u32(e.mode); }
        w.into_vec()
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = BufReader::new(b);
        header(&mut r, b'M')?;
        let n = pe(r.count(MAX_ENTRIES))?;
        let mut files = BTreeMap::new();
        let mut prev: Option<String> = None;
        for _ in 0..n {
            let path = pe(r.str_max(4096))?.to_string();
            tamila_format::validate_path(&path).map_err(|e| VcsError::Malformed(e.to_string()))?;
            if prev.as_ref().is_some_and(|p| *p >= path) { return bad("manifest: rutas desordenadas o duplicadas"); }
            let e = FileEntry { blob: h(&mut r)?, size: pe(r.u64())?, mode: pe(r.u32())? };
            prev = Some(path.clone());
            files.insert(path, e);
        }
        pe(r.finish())?;
        Ok(Self { files })
    }
    pub fn hash(&self) -> Hash { tamila_b3::hash(&self.encode()) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub manifest: Hash,
    pub parents: Vec<Hash>,
    pub author: String,
    /// Segundos Unix.
    pub timestamp: u64,
    pub message: String,
    /// Hash (hex) del commit de Git del código en el momento del snapshot.
    pub code_ref: Option<String>,
}

impl Commit {
    pub fn encode(&self) -> Vec<u8> {
        let mut w = BufWriter::new();
        w.u8(b'C').u8(VERSION).raw(self.manifest.as_bytes()).varint(self.parents.len() as u64);
        for p in &self.parents { w.raw(p.as_bytes()); }
        w.str(&self.author).u64(self.timestamp).str(&self.message);
        match &self.code_ref { Some(c) => { w.bool(true).str(c); } None => { w.bool(false); } }
        w.into_vec()
    }
    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = BufReader::new(b);
        header(&mut r, b'C')?;
        let manifest = h(&mut r)?;
        let n = pe(r.count(64))?;
        let parents = (0..n).map(|_| h(&mut r)).collect::<Result<Vec<_>>>()?;
        let author = pe(r.str_max(256))?.to_string();
        let timestamp = pe(r.u64())?;
        let message = pe(r.str_max(64 * 1024))?.to_string();
        let code_ref = if pe(r.bool())? { Some(pe(r.str_max(128))?.to_string()) } else { None };
        pe(r.finish())?;
        Ok(Self { manifest, parents, author, timestamp, message, code_ref })
    }
    pub fn hash(&self) -> Hash { tamila_b3::hash(&self.encode()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tamila_b3::hash;

    fn sample_manifest() -> Manifest {
        let mut m = Manifest::default();
        m.files.insert("a/b.bin".into(), FileEntry { blob: hash(b"1"), size: 10, mode: 0o644 });
        m.files.insert("z.txt".into(), FileEntry { blob: hash(b"2"), size: 0, mode: 0o755 });
        m
    }

    #[test]
    fn roundtrips_and_deterministic_hashes() {
        let b = Blob { size: 30, chunks: vec![ChunkEntry { hash: hash(b"x"), len: 10 }, ChunkEntry { hash: hash(b"y"), len: 20 }] };
        assert_eq!(Blob::decode(&b.encode()).unwrap(), b);
        let m = sample_manifest();
        assert_eq!(Manifest::decode(&m.encode()).unwrap(), m);
        assert_eq!(m.hash(), sample_manifest().hash());
        let c = Commit { manifest: m.hash(), parents: vec![hash(b"p1"), hash(b"p2")], author: "klard".into(), timestamp: 1_700_000_000, message: "msg\nlínea 2".into(), code_ref: Some("abc123".into()) };
        assert_eq!(Commit::decode(&c.encode()).unwrap(), c);
        let c2 = Commit { code_ref: None, parents: vec![], ..c.clone() };
        assert_eq!(Commit::decode(&c2.encode()).unwrap(), c2);
        assert_ne!(c.hash(), c2.hash());
    }

    #[test]
    fn rejects_malformed_and_hostile() {
        let m = sample_manifest().encode();
        for n in 0..m.len() { assert!(Manifest::decode(&m[..n]).is_err(), "prefijo {n}"); }
        assert!(Blob::decode(&m).is_err() && Commit::decode(&m).is_err(), "tipo equivocado");
        let mut trailing = m.clone();
        trailing.push(0);
        assert!(Manifest::decode(&trailing).is_err());
        // suma de chunks incoherente
        let mut b = Blob { size: 5, chunks: vec![ChunkEntry { hash: hash(b"x"), len: 10 }] };
        assert!(Blob::decode(&b.encode()).is_err());
        b.size = 10;
        assert!(Blob::decode(&b.encode()).is_ok());
        // rutas inseguras o desordenadas en el manifest
        for bad_paths in [vec!["../evil"], vec!["/abs"], vec!["b", "a"], vec!["a", "a"]] {
            let mut w = BufWriter::new();
            w.u8(b'M').u8(1).varint(bad_paths.len() as u64);
            for p in &bad_paths { w.str(p).raw(hash(b"x").as_bytes()).u64(0).u32(0o644); }
            assert!(Manifest::decode(&w.into_vec()).is_err(), "{bad_paths:?}");
        }
        // conteo hostil
        let mut w = BufWriter::new();
        w.u8(b'M').u8(1).varint(u64::MAX);
        assert!(Manifest::decode(&w.into_vec()).is_err());
    }
}
