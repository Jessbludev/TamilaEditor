use crate::types::{Result, UnpackError};
use std::{collections::{HashMap, VecDeque}, io::{Read, Seek, SeekFrom}, sync::Arc};
use tamila_b3::{hash, Hash};
use tamila_compressor::compression::decompress;
use tamila_format::ChunkRef;

pub fn read_stored<R: Read + Seek>(r: &mut R, c: &ChunkRef) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; c.stored_len as usize];
    r.seek(SeekFrom::Start(c.offset))?;
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// Lee, descomprime y verifica un chunk (tamaño y hash BLAKE3).
pub fn read_chunk<R: Read + Seek>(r: &mut R, c: &ChunkRef) -> Result<Vec<u8>> {
    let stored = read_stored(r, c)?;
    let raw = decompress(c.codec, &stored, c.raw_len)?;
    if hash(&raw) != c.hash { return Err(UnpackError::Integrity(format!("hash de chunk {} no coincide", c.hash.short()))); }
    Ok(raw)
}

/// Caché LRU de chunks descomprimidos, acotada en bytes.
pub struct ChunkCache {
    cap: usize,
    used: usize,
    map: HashMap<Hash, Arc<Vec<u8>>>,
    order: VecDeque<Hash>,
}
impl ChunkCache {
    pub fn new(cap_bytes: usize) -> Self { Self { cap: cap_bytes, used: 0, map: HashMap::new(), order: VecDeque::new() } }
    pub fn get(&mut self, h: &Hash) -> Option<Arc<Vec<u8>>> {
        let v = self.map.get(h)?.clone();
        if let Some(i) = self.order.iter().position(|x| x == h) { self.order.remove(i); }
        self.order.push_back(*h);
        Some(v)
    }
    pub fn put(&mut self, h: Hash, v: Arc<Vec<u8>>) {
        if v.len() > self.cap || self.map.contains_key(&h) { return; }
        self.used += v.len();
        self.map.insert(h, v);
        self.order.push_back(h);
        while self.used > self.cap {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(v) = self.map.remove(&old) { self.used -= v.len(); }
        }
    }
    pub fn used_bytes(&self) -> usize { self.used }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lru_evicts_oldest_and_respects_touch() {
        let mut c = ChunkCache::new(30);
        let (a, b, d) = (hash(b"a"), hash(b"b"), hash(b"d"));
        c.put(a, Arc::new(vec![0; 10]));
        c.put(b, Arc::new(vec![0; 10]));
        assert!(c.get(&a).is_some()); // a pasa a ser el más reciente
        c.put(d, Arc::new(vec![0; 20]));
        assert!(c.get(&b).is_none());
        assert!(c.get(&a).is_some() && c.get(&d).is_some());
        assert!(c.used_bytes() <= 30);
    }
}
