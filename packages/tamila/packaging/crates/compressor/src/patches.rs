//! Parches delta a nivel de chunk.
//!
//! Un parche contiene el índice destino completo y solo los chunks que la base no tiene.
//! Aplicarlo sobre la base exacta (verificada por hash de índice) produce un pack nuevo.
//!
//! ```text
//! "TMPT" u16 version u16 flags | base_index_hash 32 | target_index_len u64 | target_index
//! | n_chunks u32 | { hash 32 | codec u8 | raw_len u32 | stored_len u32 | stored }*
//! ```
use crate::{realtime::{PackOptions, PackWriter, Stats}, Error, Result};
use std::{collections::{HashMap, HashSet}, io::{Read, Write}};
use tamila_b3::{hash, Hash};
use tamila_format::{ByteReader, ByteWriter, ChunkRef, Codec, Entry, Index, Limits};

const PATCH_MAGIC: [u8; 4] = *b"TMPT";
const PATCH_VERSION: u16 = 1;

pub struct StoredChunk {
    pub codec: Codec,
    pub raw_len: u32,
    pub bytes: Vec<u8>,
}

/// Origen de chunks comprimidos (un `Pack` abierto, por ejemplo).
pub trait ChunkSource {
    fn stored_chunk(&self, hash: &Hash) -> Result<StoredChunk>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PatchStats {
    pub chunks_in_patch: u32,
    pub chunks_reused: u32,
    pub patch_bytes: u64,
}

fn chunk_hashes(idx: &Index) -> HashSet<Hash> {
    idx.entries.iter().flat_map(|e| e.chunks.iter().map(|c| c.hash)).collect()
}

pub fn create_patch<W: Write>(base: &Index, target: &Index, target_src: &dyn ChunkSource, mut out: W) -> Result<PatchStats> {
    let have = chunk_hashes(base);
    let mut needed: Vec<Hash> = Vec::new();
    let mut seen = HashSet::new();
    for c in target.entries.iter().flat_map(|e| e.chunks.iter()) {
        if !have.contains(&c.hash) && seen.insert(c.hash) { needed.push(c.hash); }
    }
    let reused = chunk_hashes(target).len() as u32 - needed.len() as u32;
    let target_bytes = target.encode();
    let mut w = ByteWriter::new();
    w.0.extend_from_slice(&PATCH_MAGIC);
    w.u16(PATCH_VERSION);
    w.u16(0);
    w.hash(&hash(&base.encode()));
    w.u64(target_bytes.len() as u64);
    w.0.extend_from_slice(&target_bytes);
    w.u32(needed.len() as u32);
    let mut total = w.0.len() as u64;
    out.write_all(&w.0)?;
    for h in &needed {
        let c = target_src.stored_chunk(h)?;
        let mut hd = ByteWriter::new();
        hd.hash(h);
        hd.u8(c.codec as u8);
        hd.u32(c.raw_len);
        hd.u32(c.bytes.len() as u32);
        out.write_all(&hd.0)?;
        out.write_all(&c.bytes)?;
        total += (hd.0.len() + c.bytes.len()) as u64;
    }
    out.flush()?;
    Ok(PatchStats { chunks_in_patch: needed.len() as u32, chunks_reused: reused, patch_bytes: total })
}

/// Aplica `patch` sobre la base y escribe el pack resultante en `out`.
pub fn apply_patch<R: Read, W: Write>(base: &Index, base_src: &dyn ChunkSource, mut patch: R, out: W, opts: PackOptions) -> Result<(W, Stats)> {
    let mut head = [0u8; 4 + 2 + 2 + 32 + 8];
    patch.read_exact(&mut head).map_err(|_| Error::BadPatch("cabecera truncada"))?;
    let mut r = ByteReader::new(&head);
    if r.u32().map_err(Error::Format)?.to_le_bytes() != PATCH_MAGIC { return Err(Error::BadPatch("magic")); }
    if r.u16()? != PATCH_VERSION { return Err(Error::BadPatch("versión")); }
    let _flags = r.u16()?;
    let base_hash = r.hash()?;
    let tlen = r.u64()? as usize;
    if base_hash != hash(&base.encode()) { return Err(Error::BadPatch("la base no coincide con el parche")); }
    if tlen > 1 << 31 { return Err(Error::BadPatch("índice destino demasiado grande")); }
    let mut tbytes = vec![0u8; tlen];
    patch.read_exact(&mut tbytes).map_err(|_| Error::BadPatch("índice truncado"))?;
    // Los offsets del índice destino son de otro pack: aquí solo se usan hashes/tamaños.
    let target = Index::decode(&tbytes, &Limits::default())?;
    let mut nb = [0u8; 4];
    patch.read_exact(&mut nb).map_err(|_| Error::BadPatch("conteo truncado"))?;
    let n = u32::from_le_bytes(nb);

    let mut new_chunks: HashMap<Hash, StoredChunk> = HashMap::new();
    for _ in 0..n {
        let mut h = [0u8; 32 + 1 + 4 + 4];
        patch.read_exact(&mut h).map_err(|_| Error::BadPatch("chunk truncado"))?;
        let mut r = ByteReader::new(&h);
        let (ch, codec, raw_len, stored_len) = (r.hash()?, Codec::from_u8(r.u8()?)?, r.u32()?, r.u32()? as usize);
        if raw_len > Limits::default().max_chunk_raw || stored_len > Limits::default().max_chunk_raw as usize + 1024 {
            return Err(Error::BadPatch("chunk demasiado grande"));
        }
        let mut bytes = vec![0u8; stored_len];
        patch.read_exact(&mut bytes).map_err(|_| Error::BadPatch("datos de chunk truncados"))?;
        new_chunks.insert(ch, StoredChunk { codec, raw_len, bytes });
    }

    let mut w = PackWriter::new(out, opts)?;
    for e in &target.entries {
        let mut chunks: Vec<ChunkRef> = Vec::with_capacity(e.chunks.len());
        for c in &e.chunks {
            let cr = match new_chunks.get(&c.hash) {
                Some(sc) => w.push_stored_chunk(c.hash, sc.codec, sc.raw_len, &sc.bytes)?,
                None => {
                    let sc = base_src.stored_chunk(&c.hash)?;
                    w.push_stored_chunk(c.hash, sc.codec, sc.raw_len, &sc.bytes)?
                }
            };
            if cr.raw_len != c.raw_len { return Err(Error::BadPatch("longitud de chunk inconsistente")); }
            chunks.push(cr);
        }
        w.push_entry(Entry { chunks, ..e.clone() })?;
    }
    w.finish()
}
