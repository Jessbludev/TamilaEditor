//! Adapters en memoria de los ports: permiten probar el modelo y el repo sin tocar disco.
use crate::{
    ports::{validate_ref_name, ObjectStore, RefStore, StateLog, StateStore, StoreError},
    Hash, Result,
};
use std::{collections::{BTreeMap, HashMap}, sync::Mutex};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

#[derive(Default)]
pub struct MemObjectStore {
    map: Mutex<HashMap<Hash, Vec<u8>>>,
}
impl MemObjectStore {
    pub fn new() -> Self { Self::default() }
    pub fn len(&self) -> usize { lock(&self.map).len() }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub fn remove(&self, h: &Hash) -> bool { lock(&self.map).remove(h).is_some() }
    /// Altera un byte del contenido guardado (simula corrupción en disco).
    pub fn corrupt(&self, h: &Hash) { if let Some(v) = lock(&self.map).get_mut(h) { if let Some(b) = v.first_mut() { *b ^= 0xFF; } else { v.push(1); } } }
}
impl ObjectStore for MemObjectStore {
    fn put(&self, data: &[u8]) -> std::result::Result<Hash, StoreError> {
        let h = tamila_b3::hash(data);
        lock(&self.map).entry(h).or_insert_with(|| data.to_vec());
        Ok(h)
    }
    fn get(&self, h: &Hash) -> std::result::Result<Vec<u8>, StoreError> {
        let v = lock(&self.map).get(h).cloned().ok_or(StoreError::NotFound(*h))?;
        if tamila_b3::hash(&v) != *h { return Err(StoreError::Corrupt(*h)); }
        Ok(v)
    }
    fn contains(&self, h: &Hash) -> std::result::Result<bool, StoreError> { Ok(lock(&self.map).contains_key(h)) }
}

#[derive(Default)]
pub struct MemRefStore {
    map: Mutex<BTreeMap<String, Hash>>,
}
impl MemRefStore {
    pub fn new() -> Self { Self::default() }
}
impl RefStore for MemRefStore {
    fn get(&self, name: &str) -> Result<Option<Hash>> { validate_ref_name(name)?; Ok(lock(&self.map).get(name).copied()) }
    fn compare_and_set(&self, name: &str, expected: Option<Hash>, new: Option<Hash>) -> Result<bool> {
        validate_ref_name(name)?;
        let mut m = lock(&self.map);
        if m.get(name).copied() != expected { return Ok(false); }
        match new { Some(h) => { m.insert(name.to_string(), h); } None => { m.remove(name); } }
        Ok(true)
    }
    fn list(&self, prefix: &str) -> Result<Vec<(String, Hash)>> { Ok(lock(&self.map).iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), *v)).collect()) }
}

#[derive(Default)]
pub struct MemStateStore {
    map: Mutex<HashMap<String, (u64, StateLog)>>,
}
impl MemStateStore {
    pub fn new() -> Self { Self::default() }
}
impl StateStore for MemStateStore {
    fn append_op(&self, key: &str, op: &[u8]) -> Result<u64> {
        let mut m = lock(&self.map);
        let (seq, log) = m.entry(key.to_string()).or_default();
        *seq += 1;
        log.ops.push((*seq, op.to_vec()));
        Ok(*seq)
    }
    fn save_snapshot(&self, key: &str, snapshot: &[u8]) -> Result<u64> {
        let mut m = lock(&self.map);
        let (seq, log) = m.entry(key.to_string()).or_default();
        *seq += 1;
        *log = StateLog { snapshot: Some((*seq, snapshot.to_vec())), ops: vec![] };
        Ok(*seq)
    }
    fn load(&self, key: &str) -> Result<Option<StateLog>> { Ok(lock(&self.map).get(key).map(|(_, l)| l.clone())) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use tamila_compressor::Chunker;

    fn small() -> Chunker { Chunker::Cdc { min: 512, avg: 2048, max: 8192 } }
    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x >> 8) as u8 }).collect()
    }
    fn commit(store: &dyn ObjectStore, m: &Manifest, parents: &[Hash], ts: u64, msg: &str) -> Hash {
        let mh = put_manifest(store, m).unwrap();
        put_commit(store, &Commit { manifest: mh, parents: parents.to_vec(), author: "t".into(), timestamp: ts, message: msg.into(), code_ref: None }).unwrap()
    }
    fn manifest_of(store: &dyn ObjectStore, files: &[(&str, &[u8])]) -> Manifest {
        let mut m = Manifest::default();
        for (p, d) in files {
            let (bh, b) = ingest(store, *d, &small()).unwrap();
            m.files.insert(p.to_string(), FileEntry { blob: bh, size: b.size, mode: 0o644 });
        }
        m
    }

    #[test]
    fn ingest_roundtrip_and_chunk_level_dedupe() {
        let store = MemObjectStore::new();
        let big = noise(300_000, 1);
        let (bh, blob) = ingest(&store, &big[..], &small()).unwrap();
        assert!(blob.chunks.len() > 20);
        let mut out = Vec::new();
        assert_eq!(read_blob(&store, &load_blob(&store, &bh).unwrap(), &mut out).unwrap(), 300_000);
        assert_eq!(out, big);
        // editar 100 bytes en medio reescribe solo unos pocos chunks
        let before = store.len();
        let mut edited = big.clone();
        edited[150_000..150_100].copy_from_slice(&[9; 100]);
        ingest(&store, &edited[..], &small()).unwrap();
        let added = store.len() - before;
        assert!(added <= 6, "se añadieron {added} objetos (chunks nuevos + blob)");
        // vacío y reingesta idéntica
        let (_, empty) = ingest(&store, &b""[..], &small()).unwrap();
        assert_eq!((empty.size, empty.chunks.len()), (0, 0));
        let n = store.len();
        ingest(&store, &big[..], &small()).unwrap();
        assert_eq!(store.len(), n, "reingesta idéntica no añade nada");
    }

    #[test]
    fn diff_cases() {
        let s = MemObjectStore::new();
        let a = manifest_of(&s, &[("keep", b"1"), ("mod", b"old"), ("del", b"x")]);
        let mut b = manifest_of(&s, &[("keep", b"1"), ("mod", b"new"), ("add", b"y")]);
        let d = diff(&a, &b);
        let kinds: Vec<_> = d.iter().map(|c| (c.path().to_string(), matches!(c, Change::Added { .. }), matches!(c, Change::Deleted { .. }))).collect();
        assert_eq!(kinds, [("add".into(), true, false), ("del".into(), false, true), ("mod".into(), false, false)]);
        assert!(diff(&a, &a).is_empty());
        b.files.get_mut("keep").unwrap().mode = 0o755;
        assert!(diff(&a, &b).iter().any(|c| matches!(c, Change::Modified { path, .. } if path == "keep")), "cambio de modo");
    }

    #[test]
    fn history_ancestry_and_merge_base() {
        let s = MemObjectStore::new();
        let m = Manifest::default();
        //   c1 ─ c2 ─ c4 ─ c6(merge c4+c5)
        //     └─ c3 ─ c5 ──┘
        let c1 = commit(&s, &m, &[], 100, "c1");
        let c2 = commit(&s, &m, &[c1], 200, "c2");
        let c3 = commit(&s, &m, &[c1], 250, "c3");
        let c4 = commit(&s, &m, &[c2], 300, "c4");
        let c5 = commit(&s, &m, &[c3], 350, "c5");
        let c6 = commit(&s, &m, &[c4, c5], 400, "c6");
        let msgs = |h: &Hash, n| history(&s, h, n).unwrap().into_iter().map(|(_, c)| c.message).collect::<Vec<_>>();
        assert_eq!(msgs(&c6, 99), ["c6", "c5", "c4", "c3", "c2", "c1"]);
        assert_eq!(msgs(&c6, 2), ["c6", "c5"]);
        assert_eq!(msgs(&c4, 99), ["c4", "c2", "c1"]);
        assert!(is_ancestor(&s, &c1, &c6).unwrap() && is_ancestor(&s, &c3, &c5).unwrap());
        assert!(!is_ancestor(&s, &c4, &c5).unwrap() && !is_ancestor(&s, &c6, &c1).unwrap());
        assert_eq!(merge_base(&s, &c4, &c5).unwrap(), Some(c1));
        assert_eq!(merge_base(&s, &c2, &c4).unwrap(), Some(c2));
        let orphan = commit(&s, &m, &[], 999, "otro");
        assert_eq!(merge_base(&s, &c6, &orphan).unwrap(), None);
    }

    #[test]
    fn reachability_and_fsck() {
        let s = MemObjectStore::new();
        let m1 = manifest_of(&s, &[("a", &noise(20_000, 3)), ("b", b"small")]);
        let c1 = commit(&s, &m1, &[], 1, "c1");
        let m2 = manifest_of(&s, &[("a", &noise(20_000, 3)), ("c", b"other")]);
        let c2 = commit(&s, &m2, &[c1], 2, "c2");
        let _garbage = s.put(b"nadie me referencia").unwrap();
        let live = reachable(&s, &[c2]).unwrap();
        assert!(live.contains(&c1) && live.contains(&c2) && !live.contains(&_garbage));
        assert_eq!(live.len(), s.len() - 1, "todo salvo la basura");
        let rep = fsck(&s, &[c2]).unwrap();
        assert!(rep.is_ok(), "{rep:?}");
        assert_eq!(rep.checked as usize, live.len());

        // un chunk desaparece y otro se corrompe
        let blob_a = load_blob(&s, &m1.files["a"].blob).unwrap();
        s.remove(&blob_a.chunks[0].hash);
        let blob_c = load_blob(&s, &m2.files["c"].blob).unwrap();
        s.corrupt(&blob_c.chunks[0].hash);
        let rep = fsck(&s, &[c2]).unwrap();
        assert_eq!((rep.missing, rep.corrupt), (vec![blob_a.chunks[0].hash], vec![blob_c.chunks[0].hash]));
        // un commit corrupto no tumba el recorrido
        s.corrupt(&c1);
        assert!(fsck(&s, &[c2]).unwrap().corrupt.contains(&c1));
    }

    #[test]
    fn refs_cas_and_state_log() {
        let r = MemRefStore::new();
        let (a, b) = (tamila_b3::hash(b"a"), tamila_b3::hash(b"b"));
        assert!(r.compare_and_set("heads/main", None, Some(a)).unwrap());
        assert!(!r.compare_and_set("heads/main", None, Some(b)).unwrap(), "ya existe");
        assert!(!r.compare_and_set("heads/main", Some(b), Some(b)).unwrap(), "esperado incorrecto");
        assert!(r.compare_and_set("heads/main", Some(a), Some(b)).unwrap());
        r.compare_and_set("tags/v1", None, Some(a)).unwrap();
        assert_eq!(r.list("heads/").unwrap(), [("heads/main".to_string(), b)]);
        assert!(r.compare_and_set("heads/main", Some(b), None).unwrap());
        assert_eq!(r.get("heads/main").unwrap(), None);
        assert!(r.get("../x").is_err());

        let st = MemStateStore::new();
        assert_eq!(st.load("scene").unwrap(), None);
        assert_eq!(st.save_snapshot("scene", b"S0").unwrap(), 1);
        st.append_op("scene", b"op1").unwrap();
        st.append_op("scene", b"op2").unwrap();
        let log = st.load("scene").unwrap().unwrap();
        assert_eq!((log.snapshot.unwrap().1, log.ops.len()), (b"S0".to_vec(), 2));
        st.save_snapshot("scene", b"S1").unwrap(); // compactación: el op-log se vacía
        let log = st.load("scene").unwrap().unwrap();
        assert_eq!((log.snapshot.unwrap().1, log.ops.len()), (b"S1".to_vec(), 0));
    }
}
