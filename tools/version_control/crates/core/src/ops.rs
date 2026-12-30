//! Operaciones sobre los ports (sin IO propio).
use crate::{
    model::{Blob, ChunkEntry, Commit, Manifest},
    ports::{ObjectStore, StoreError},
    Hash, Result, VcsError,
};
use std::{
    collections::{BinaryHeap, HashSet},
    io::{Read, Write},
};
use tamila_compressor::{ChunkReader, Chunker};

/// Trocea `r` (CDC), guarda cada chunk y el blob. Devuelve el hash del blob y el blob.
/// Memoria acotada al tamaño máximo de chunk; chunks ya presentes no se reescriben (dedupe del store).
pub fn ingest<R: Read>(store: &dyn ObjectStore, r: R, chunker: &Chunker) -> Result<(Hash, Blob)> {
    let mut rd = ChunkReader::new(r, *chunker);
    let (mut chunks, mut size) = (Vec::new(), 0u64);
    while let Some(c) = rd.next_chunk()? {
        let hash = store.put(&c)?;
        size += c.len() as u64;
        chunks.push(ChunkEntry { hash, len: c.len() as u32 });
    }
    let blob = Blob { size, chunks };
    let bh = store.put(&blob.encode())?;
    if bh != blob.hash() { return Err(VcsError::Integrity("el store devolvió un hash distinto al del blob".into())); }
    Ok((bh, blob))
}

pub fn load_blob(store: &dyn ObjectStore, h: &Hash) -> Result<Blob> { Blob::decode(&store.get(h)?) }
pub fn load_manifest(store: &dyn ObjectStore, h: &Hash) -> Result<Manifest> { Manifest::decode(&store.get(h)?) }
pub fn load_commit(store: &dyn ObjectStore, h: &Hash) -> Result<Commit> { Commit::decode(&store.get(h)?) }
pub fn put_manifest(store: &dyn ObjectStore, m: &Manifest) -> Result<Hash> { Ok(store.put(&m.encode())?) }
pub fn put_commit(store: &dyn ObjectStore, c: &Commit) -> Result<Hash> { Ok(store.put(&c.encode())?) }

/// Escribe el contenido del blob en `out` verificando la longitud de cada chunk.
pub fn read_blob(store: &dyn ObjectStore, blob: &Blob, out: &mut impl Write) -> Result<u64> {
    let mut n = 0;
    for c in &blob.chunks {
        let data = store.get(&c.hash)?;
        if data.len() != c.len as usize { return Err(VcsError::Integrity(format!("chunk {} con longitud {} (esperada {})", c.hash.short(), data.len(), c.len))); }
        out.write_all(&data)?;
        n += data.len() as u64;
    }
    Ok(n)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added { path: String, blob: Hash },
    Modified { path: String, old: Hash, new: Hash },
    Deleted { path: String, blob: Hash },
}
impl Change {
    pub fn path(&self) -> &str { match self { Change::Added { path, .. } | Change::Modified { path, .. } | Change::Deleted { path, .. } => path } }
}

/// Diferencias `a → b`, ordenadas por ruta. Un cambio solo de modo cuenta como modificación.
pub fn diff(a: &Manifest, b: &Manifest) -> Vec<Change> {
    let mut out = Vec::new();
    let (mut ia, mut ib) = (a.files.iter().peekable(), b.files.iter().peekable());
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => break,
            (Some((pa, ea)), None) => { out.push(Change::Deleted { path: (*pa).clone(), blob: ea.blob }); ia.next(); }
            (None, Some((pb, eb))) => { out.push(Change::Added { path: (*pb).clone(), blob: eb.blob }); ib.next(); }
            (Some((pa, ea)), Some((pb, eb))) => match pa.cmp(pb) {
                std::cmp::Ordering::Less => { out.push(Change::Deleted { path: (*pa).clone(), blob: ea.blob }); ia.next(); }
                std::cmp::Ordering::Greater => { out.push(Change::Added { path: (*pb).clone(), blob: eb.blob }); ib.next(); }
                std::cmp::Ordering::Equal => {
                    if ea != eb { out.push(Change::Modified { path: (*pa).clone(), old: ea.blob, new: eb.blob }); }
                    ia.next();
                    ib.next();
                }
            },
        }
    }
    out
}

/// Commits alcanzables desde `head`, del más reciente al más antiguo (por timestamp; empate por hash).
pub fn history(store: &dyn ObjectStore, head: &Hash, limit: usize) -> Result<Vec<(Hash, Commit)>> {
    let mut heap = BinaryHeap::new();
    let mut seen = HashSet::new();
    let first = load_commit(store, head)?;
    heap.push((first.timestamp, *head));
    seen.insert(*head);
    let mut cache = std::collections::HashMap::from([(*head, first)]);
    let mut out = Vec::new();
    while let Some((_, h)) = heap.pop() {
        if out.len() >= limit { break; }
        let c = cache.remove(&h).expect("cargado al encolar");
        for p in &c.parents {
            if seen.insert(*p) {
                let pc = load_commit(store, p)?;
                heap.push((pc.timestamp, *p));
                cache.insert(*p, pc);
            }
        }
        out.push((h, c));
    }
    Ok(out)
}

fn ancestors(store: &dyn ObjectStore, from: &Hash) -> Result<HashSet<Hash>> {
    let (mut seen, mut stack) = (HashSet::from([*from]), vec![*from]);
    while let Some(h) = stack.pop() {
        for p in load_commit(store, &h)?.parents { if seen.insert(p) { stack.push(p); } }
    }
    Ok(seen)
}

pub fn is_ancestor(store: &dyn ObjectStore, ancestor: &Hash, descendant: &Hash) -> Result<bool> { Ok(ancestors(store, descendant)?.contains(ancestor)) }

/// Ancestro común más reciente (el primero hallado recorriendo `b` por timestamp). En historias con
/// fusiones cruzadas puede no ser el único óptimo.
pub fn merge_base(store: &dyn ObjectStore, a: &Hash, b: &Hash) -> Result<Option<Hash>> {
    let of_a = ancestors(store, a)?;
    let (mut heap, mut seen) = (BinaryHeap::new(), HashSet::from([*b]));
    heap.push((load_commit(store, b)?.timestamp, *b));
    while let Some((_, h)) = heap.pop() {
        if of_a.contains(&h) { return Ok(Some(h)); }
        for p in load_commit(store, &h)?.parents {
            if seen.insert(p) { heap.push((load_commit(store, &p)?.timestamp, p)); }
        }
    }
    Ok(None)
}

/// Todos los objetos (commits, manifests, blobs, chunks) alcanzables desde `roots`: la entrada del GC.
pub fn reachable(store: &dyn ObjectStore, roots: &[Hash]) -> Result<HashSet<Hash>> {
    let mut live = HashSet::new();
    let mut stack: Vec<Hash> = roots.to_vec();
    let mut manifests = HashSet::new();
    while let Some(c) = stack.pop() {
        if !live.insert(c) { continue; }
        let commit = load_commit(store, &c)?;
        stack.extend(commit.parents);
        if manifests.insert(commit.manifest) {
            live.insert(commit.manifest);
            let m = load_manifest(store, &commit.manifest)?;
            for e in m.files.values() {
                if live.insert(e.blob) {
                    for ch in load_blob(store, &e.blob)?.chunks { live.insert(ch.hash); }
                }
            }
        }
    }
    Ok(live)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FsckReport {
    pub checked: u64,
    pub missing: Vec<Hash>,
    pub corrupt: Vec<Hash>,
}
impl FsckReport {
    pub fn is_ok(&self) -> bool { self.missing.is_empty() && self.corrupt.is_empty() }
}

/// Recorre todo lo alcanzable desde `roots` verificando que cada objeto exista y sea íntegro.
/// No aborta en el primer problema: informa todos los hashes faltantes/corruptos.
pub fn fsck(store: &dyn ObjectStore, roots: &[Hash]) -> Result<FsckReport> {
    let mut rep = FsckReport::default();
    let mut seen = HashSet::new();
    enum Kind { Commit, Manifest, Blob, Chunk }
    let mut stack: Vec<(Hash, Kind)> = roots.iter().map(|r| (*r, Kind::Commit)).collect();
    while let Some((h, kind)) = stack.pop() {
        if !seen.insert(h) { continue; }
        rep.checked += 1;
        let bytes = match store.get(&h) {
            Ok(b) => b,
            Err(StoreError::NotFound(_)) => { rep.missing.push(h); continue; }
            Err(StoreError::Corrupt(_)) => { rep.corrupt.push(h); continue; }
            Err(e) => return Err(e.into()),
        };
        let parsed = (|| -> Result<Vec<(Hash, Kind)>> {
            Ok(match kind {
                Kind::Commit => { let c = Commit::decode(&bytes)?; c.parents.into_iter().map(|p| (p, Kind::Commit)).chain([(c.manifest, Kind::Manifest)]).collect() }
                Kind::Manifest => Manifest::decode(&bytes)?.files.values().map(|e| (e.blob, Kind::Blob)).collect(),
                Kind::Blob => Blob::decode(&bytes)?.chunks.into_iter().map(|c| (c.hash, Kind::Chunk)).collect(),
                Kind::Chunk => vec![],
            })
        })();
        match parsed { Ok(children) => stack.extend(children), Err(_) => rep.corrupt.push(h) }
    }
    rep.missing.sort();
    rep.corrupt.sort();
    Ok(rep)
}
