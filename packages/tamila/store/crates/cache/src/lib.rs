//! Object store en disco: `objects/ab/cdef…` (hash hex partido 2/62).
//!
//! - escritura atómica (temporal en el mismo FS + `rename`), idempotente y segura ante concurrencia;
//! - cada lectura verifica el hash: un objeto corrupto se detecta y se pone en cuarentena (se borra);
//! - `gc` elimina todo lo que no esté en el conjunto de hashes vivos.
use std::{collections::HashSet, fs, io::{self, Read, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};
use tamila_b3::{hash, Hash};

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("E/S: {0}")]
    Io(#[from] io::Error),
    #[error("objeto no encontrado: {0}")]
    NotFound(Hash),
    #[error("objeto corrupto (eliminado): {0}")]
    Corrupt(Hash),
    #[error("el contenido no coincide con el hash esperado {expected} (real {actual})")]
    HashMismatch { expected: Hash, actual: Hash },
}
pub type Result<T> = std::result::Result<T, CacheError>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GcStats { pub removed: u64, pub freed_bytes: u64, pub kept: u64 }

#[derive(Debug, Clone)]
pub struct ObjectStore { root: PathBuf }

static TMP: AtomicU64 = AtomicU64::new(0);

impl ObjectStore {
    /// Crea la estructura si hace falta y limpia temporales abandonados por caídas anteriores.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(root.join("objects"))?;
        let tmp = root.join("tmp");
        fs::create_dir_all(&tmp)?;
        for e in fs::read_dir(&tmp)? { let _ = fs::remove_file(e?.path()); }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path { &self.root }
    pub fn path_of(&self, h: &Hash) -> PathBuf {
        let hex = h.to_hex();
        self.root.join("objects").join(&hex[..2]).join(&hex[2..])
    }
    pub fn contains(&self, h: &Hash) -> bool { self.path_of(h).is_file() }

    pub fn put(&self, data: &[u8]) -> Result<Hash> {
        let h = hash(data);
        self.write_object(&h, data)?;
        Ok(h)
    }

    /// Como `put`, pero exige que el contenido tenga el hash anunciado (descargas de terceros).
    pub fn put_expected(&self, expected: &Hash, data: &[u8]) -> Result<()> {
        let actual = hash(data);
        if actual != *expected { return Err(CacheError::HashMismatch { expected: *expected, actual }); }
        self.write_object(expected, data)
    }

    fn write_object(&self, h: &Hash, data: &[u8]) -> Result<()> {
        let dest = self.path_of(h);
        if dest.is_file() { return Ok(()); }
        fs::create_dir_all(dest.parent().unwrap())?;
        let tmp = self.root.join("tmp").join(format!("{}-{}", std::process::id(), TMP.fetch_add(1, Ordering::Relaxed)));
        let res = (|| -> io::Result<()> {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(data)?;
            f.sync_all()?;
            fs::rename(&tmp, &dest)
        })();
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
            if dest.is_file() { return Ok(()); } // otro escritor ganó la carrera con el mismo contenido
        }
        Ok(res?)
    }

    pub fn get(&self, h: &Hash) -> Result<Vec<u8>> {
        let p = self.path_of(h);
        let mut buf = Vec::new();
        match fs::File::open(&p) {
            Ok(mut f) => { f.read_to_end(&mut buf)?; }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(CacheError::NotFound(*h)),
            Err(e) => return Err(e.into()),
        }
        if hash(&buf) != *h { let _ = fs::remove_file(&p); return Err(CacheError::Corrupt(*h)); }
        Ok(buf)
    }

    pub fn remove(&self, h: &Hash) -> Result<bool> {
        match fs::remove_file(self.path_of(h)) { Ok(()) => Ok(true), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false), Err(e) => Err(e.into()) }
    }

    /// Todos los objetos presentes (ignora archivos ajenos con nombres que no sean hashes).
    pub fn list(&self) -> Result<Vec<(Hash, u64)>> {
        let mut out = Vec::new();
        for d in fs::read_dir(self.root.join("objects"))? {
            let d = d?;
            let Some(prefix) = d.file_name().to_str().map(str::to_string) else { continue };
            if prefix.len() != 2 || !d.file_type()?.is_dir() { continue; }
            for f in fs::read_dir(d.path())? {
                let f = f?;
                let Some(rest) = f.file_name().to_str().map(str::to_string) else { continue };
                if let Ok(h) = Hash::from_hex(&format!("{prefix}{rest}")) { out.push((h, f.metadata()?.len())); }
            }
        }
        out.sort();
        Ok(out)
    }
    pub fn total_size(&self) -> Result<u64> { Ok(self.list()?.iter().map(|(_, s)| s).sum()) }

    pub fn gc(&self, live: &HashSet<Hash>) -> Result<GcStats> {
        let mut st = GcStats::default();
        for (h, size) in self.list()? {
            if live.contains(&h) { st.kept += 1; } else if self.remove(&h)? { st.removed += 1; st.freed_bytes += size; }
        }
        Ok(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_get_dedupe_and_layout() {
        let d = tempfile::tempdir().unwrap();
        let s = ObjectStore::open(d.path()).unwrap();
        let h = s.put(b"hola tamila").unwrap();
        assert_eq!(s.put(b"hola tamila").unwrap(), h, "idempotente");
        assert_eq!(s.get(&h).unwrap(), b"hola tamila");
        assert!(s.contains(&h));
        let hex = h.to_hex();
        assert!(d.path().join("objects").join(&hex[..2]).join(&hex[2..]).is_file());
        assert_eq!(s.list().unwrap(), vec![(h, 11)]);
        assert!(matches!(s.get(&hash(b"otro")), Err(CacheError::NotFound(_))));
        assert_eq!(s.put(b"").unwrap(), hash(b""), "objeto vacío válido");
    }

    #[test]
    fn expected_hash_is_enforced() {
        let d = tempfile::tempdir().unwrap();
        let s = ObjectStore::open(d.path()).unwrap();
        assert!(matches!(s.put_expected(&hash(b"a"), b"b"), Err(CacheError::HashMismatch { .. })));
        assert!(s.list().unwrap().is_empty(), "no se guarda nada si no coincide");
        s.put_expected(&hash(b"a"), b"a").unwrap();
        assert!(s.contains(&hash(b"a")));
    }

    #[test]
    fn corruption_is_detected_and_quarantined() {
        let d = tempfile::tempdir().unwrap();
        let s = ObjectStore::open(d.path()).unwrap();
        let h = s.put(b"contenido original").unwrap();
        fs::write(s.path_of(&h), b"manipulado!!!!!!!").unwrap();
        assert!(matches!(s.get(&h), Err(CacheError::Corrupt(_))));
        assert!(!s.contains(&h), "el objeto corrupto se elimina para poder re-descargarlo");
        s.put(b"contenido original").unwrap();
        assert!(s.get(&h).is_ok());
    }

    #[test]
    fn gc_keeps_only_live_and_open_cleans_tmp() {
        let d = tempfile::tempdir().unwrap();
        let s = ObjectStore::open(d.path()).unwrap();
        let (a, b, c) = (s.put(b"aaaa").unwrap(), s.put(b"bbbbbb").unwrap(), s.put(b"c").unwrap());
        let st = s.gc(&HashSet::from([a])).unwrap();
        assert_eq!(st, GcStats { removed: 2, freed_bytes: 7, kept: 1 });
        assert!(s.contains(&a) && !s.contains(&b) && !s.contains(&c));
        assert_eq!(s.total_size().unwrap(), 4);
        fs::write(d.path().join("tmp/9999-1"), b"a medias").unwrap(); // residuo de una caída
        fs::write(d.path().join("objects/README"), b"ajeno").unwrap();
        let s2 = ObjectStore::open(d.path()).unwrap();
        assert_eq!(fs::read_dir(d.path().join("tmp")).unwrap().count(), 0);
        assert_eq!(s2.list().unwrap().len(), 1, "archivos ajenos se ignoran");
    }

    #[test]
    fn concurrent_writers_same_content() {
        let d = tempfile::tempdir().unwrap();
        let s = ObjectStore::open(d.path()).unwrap();
        let data = vec![7u8; 200_000];
        let hs: Vec<_> = (0..8).map(|_| { let s = s.clone(); let data = data.clone(); std::thread::spawn(move || s.put(&data).unwrap()) }).collect();
        let hashes: Vec<Hash> = hs.into_iter().map(|t| t.join().unwrap()).collect();
        assert!(hashes.iter().all(|h| *h == hash(&data)));
        assert_eq!(s.get(&hashes[0]).unwrap(), data);
        assert_eq!(s.list().unwrap().len(), 1);
    }
}
