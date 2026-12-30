//! Lectura de packs `.tpk`: acceso aleatorio, verificación, extracción segura y
//! origen de chunks para parches.
pub mod chunks;
pub mod formating;
pub mod index;
pub mod integrity;
pub mod location;
pub mod types;

use chunks::{read_chunk, read_stored, ChunkCache};
use std::{collections::HashMap, fs::File, io::{Read, Seek, Write}, path::Path, sync::{Arc, Mutex, MutexGuard}};
use tamila_b3::{Hash, Hasher};
use tamila_compressor::{ChunkSource, StoredChunk};
use tamila_format::{ChunkRef, Entry, EntryKind, Footer, Index, Limits};
pub use types::{PackInfo, Problem, Result, UnpackError, VerifyReport};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// Pack abierto. Es `Sync` si `R: Send`: las lecturas se serializan internamente.
pub struct Pack<R> {
    reader: Mutex<R>,
    index: Index,
    footer: Footer,
    file_len: u64,
    by_hash: HashMap<Hash, ChunkRef>,
    cache: Mutex<ChunkCache>,
}

impl Pack<File> {
    pub fn open_path(p: impl AsRef<Path>) -> Result<Self> { Self::open(File::open(p)?) }
}

impl<R: Read + Seek> Pack<R> {
    pub fn open(r: R) -> Result<Self> { Self::open_with(r, &Limits::default(), 64 * 1024 * 1024) }

    pub fn open_with(mut r: R, limits: &Limits, cache_bytes: usize) -> Result<Self> {
        let (footer, index, file_len) = index::read_index(&mut r, limits)?;
        let by_hash = index.entries.iter().flat_map(|e| e.chunks.iter()).map(|c| (c.hash, *c)).collect();
        Ok(Self { reader: Mutex::new(r), index, footer, file_len, by_hash, cache: Mutex::new(ChunkCache::new(cache_bytes)) })
    }

    pub fn index(&self) -> &Index { &self.index }
    pub fn entry(&self, path: &str) -> Result<&Entry> {
        let p = location::normalize(path)?;
        self.index.find(&p).ok_or(UnpackError::NotFound(p))
    }
    pub fn contains(&self, path: &str) -> bool { self.entry(path).is_ok() }

    pub fn info(&self) -> PackInfo {
        let files = self.index.entries.iter().filter(|e| e.kind == EntryKind::File);
        PackInfo {
            version: self.footer.version,
            files: files.clone().count() as u64,
            dirs: self.index.entries.iter().filter(|e| e.kind == EntryKind::Dir).count() as u64,
            raw_bytes: files.map(|e| e.size).sum(),
            pack_bytes: self.file_len,
            index_hash: self.footer.index_hash,
        }
    }

    /// Hijos directos de un directorio ("" = raíz).
    pub fn list_dir(&self, dir: &str) -> Result<Vec<&Entry>> {
        let d = location::normalize(dir)?;
        if !d.is_empty() && self.index.find(&d).is_none_or(|e| e.kind != EntryKind::Dir) { return Err(UnpackError::NotFound(d)); }
        Ok(location::children(&self.index, &d))
    }

    fn chunk(&self, c: &ChunkRef) -> Result<Arc<Vec<u8>>> {
        if let Some(v) = lock(&self.cache).get(&c.hash) { return Ok(v); }
        let raw = Arc::new(read_chunk(&mut *lock(&self.reader), c)?);
        lock(&self.cache).put(c.hash, raw.clone());
        Ok(raw)
    }

    /// Escribe el archivo en `out`, verificando el hash de contenido al final.
    pub fn read_file_to<W: Write>(&self, path: &str, out: &mut W) -> Result<u64> {
        let e = self.entry(path)?;
        if e.kind != EntryKind::File { return Err(UnpackError::NotAFile(e.path.clone())); }
        let mut h = Hasher::new();
        let mut n = 0u64;
        for c in &e.chunks {
            let raw = self.chunk(c)?;
            h.update(&raw);
            out.write_all(&raw)?;
            n += raw.len() as u64;
        }
        if n != e.size || h.finalize() != e.content_hash {
            return Err(UnpackError::Integrity(format!("contenido de {:?} no coincide con su hash", e.path)));
        }
        Ok(n)
    }

    pub fn read_file(&self, path: &str) -> Result<Vec<u8>> {
        let mut v = Vec::with_capacity(self.entry(path)?.size.min(1 << 28) as usize);
        self.read_file_to(path, &mut v)?;
        Ok(v)
    }

    /// Extrae todo bajo `dest`. Rechaza rutas inseguras y no sigue symlinks.
    /// Con `overwrite = false` falla si el archivo ya existe.
    pub fn extract_all(&self, dest: &Path, overwrite: bool) -> Result<u64> {
        std::fs::create_dir_all(dest)?;
        let mut total = 0;
        for e in &self.index.entries {
            let target = location::safe_join(dest, &e.path)?;
            match e.kind {
                EntryKind::Dir => std::fs::create_dir_all(&target)?,
                EntryKind::File => {
                    if let Some(p) = target.parent() { std::fs::create_dir_all(p)?; }
                    if std::fs::symlink_metadata(&target).is_ok() {
                        if !overwrite { return Err(UnpackError::Exists(e.path.clone())); }
                        std::fs::remove_file(&target)?;
                    }
                    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&target)?;
                    total += self.read_file_to(&e.path, &mut f)?;
                    f.flush()?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        f.set_permissions(std::fs::Permissions::from_mode(e.mode & 0o777))?;
                    }
                }
            }
        }
        Ok(total)
    }

    pub fn verify(&self) -> Result<VerifyReport> { integrity::verify(&mut *lock(&self.reader), &self.index) }
}

impl<R: Read + Seek> ChunkSource for Pack<R> {
    fn stored_chunk(&self, h: &Hash) -> tamila_compressor::Result<StoredChunk> {
        let c = self.by_hash.get(h).ok_or(tamila_compressor::Error::MissingChunk(*h))?;
        let bytes = read_stored(&mut *lock(&self.reader), c).map_err(|e| tamila_compressor::Error::Integrity(e.to_string()))?;
        Ok(StoredChunk { codec: c.codec, raw_len: c.raw_len, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tamila_compressor::{apply_patch, create_patch, pack_dir, Chunker, FileMeta, MapOptions, PackOptions, PackWriter};
    use tamila_format::{Footer, Header, VERSION};

    fn sample_tree(root: &Path) {
        std::fs::create_dir_all(root.join("assets/tex")).unwrap();
        std::fs::write(root.join("project.toml"), b"name = \"demo\"\n").unwrap();
        std::fs::write(root.join("assets/tex/a.bin"), (0..300_000u32).map(|i| (i.wrapping_mul(2654435761) >> 22) as u8).collect::<Vec<_>>()).unwrap();
        std::fs::write(root.join("assets/notes.txt"), "tamila ".repeat(10_000)).unwrap();
        std::fs::write(root.join("empty"), b"").unwrap();
    }
    fn small_opts() -> PackOptions { PackOptions { chunker: Chunker::Cdc { min: 1024, avg: 4096, max: 16384 }, ..Default::default() } }
    fn build(root: &Path) -> Vec<u8> { pack_dir(root, Vec::new(), small_opts(), &MapOptions::default()).unwrap().0 }

    #[test]
    fn roundtrip_read_list_extract_verify() {
        let src = tempfile::tempdir().unwrap();
        sample_tree(src.path());
        let bytes = build(src.path());
        let pack = Pack::open(Cursor::new(bytes)).unwrap();
        let info = pack.info();
        assert_eq!((info.files, info.dirs), (4, 2));
        assert_eq!(pack.read_file("/project.toml").unwrap(), std::fs::read(src.path().join("project.toml")).unwrap());
        assert_eq!(pack.read_file("assets/tex/a.bin").unwrap(), std::fs::read(src.path().join("assets/tex/a.bin")).unwrap());
        assert!(pack.read_file("empty").unwrap().is_empty());
        let names: Vec<_> = pack.list_dir("assets").unwrap().iter().map(|e| e.path.clone()).collect();
        assert_eq!(names, ["assets/notes.txt", "assets/tex"]);
        assert!(matches!(pack.read_file("assets"), Err(UnpackError::NotAFile(_))));
        assert!(matches!(pack.read_file("nope"), Err(UnpackError::NotFound(_))));
        assert!(pack.verify().unwrap().is_ok());
        assert!(formating::format_listing(pack.index()).contains("assets/tex/"));

        let out = tempfile::tempdir().unwrap();
        pack.extract_all(out.path(), false).unwrap();
        assert_eq!(std::fs::read(out.path().join("assets/notes.txt")).unwrap(), std::fs::read(src.path().join("assets/notes.txt")).unwrap());
        assert!(matches!(pack.extract_all(out.path(), false), Err(UnpackError::Exists(_))));
        pack.extract_all(out.path(), true).unwrap();
    }

    #[test]
    fn detects_corruption() {
        let src = tempfile::tempdir().unwrap();
        sample_tree(src.path());
        let good = build(src.path());
        // 1) byte alterado en la región de datos
        let mut bad = good.clone();
        bad[100] ^= 0xFF;
        let pack = Pack::open(Cursor::new(bad)).unwrap(); // el índice sigue intacto
        let rep = pack.verify().unwrap();
        assert!(!rep.is_ok());
        assert!(!formating::format_report(&rep).is_empty());
        // 2) índice alterado
        let f = Footer::decode(&good[good.len() - 64..]).unwrap();
        let mut bad = good.clone();
        bad[f.index_offset as usize + 5] ^= 1;
        assert!(Pack::open(Cursor::new(bad)).is_err());
        // 3) truncado / basura
        assert!(Pack::open(Cursor::new(good[..good.len() - 10].to_vec())).is_err());
        assert!(Pack::open(Cursor::new(vec![0u8; 200])).is_err());
    }

    #[test]
    fn rejects_hostile_index_paths() {
        // pack con ruta "../evil" construido a mano (el índice tiene hash válido)
        let mut idx = Index::default();
        idx.entries.push(Entry { path: "../evil".into(), kind: EntryKind::File, mode: 0o644, mtime: 0, size: 0, content_hash: tamila_b3::hash(b""), chunks: vec![] });
        let ib = idx.encode();
        let mut v = Header::new().encode().to_vec();
        let off = v.len() as u64;
        v.extend_from_slice(&ib);
        v.extend_from_slice(&Footer { index_offset: off, index_len: ib.len() as u64, index_hash: tamila_b3::hash(&ib), flags: 0, version: VERSION }.encode());
        assert!(matches!(Pack::open(Cursor::new(v)), Err(UnpackError::Format(_))));
    }

    #[test]
    fn delta_patch_roundtrip() {
        let v1 = tempfile::tempdir().unwrap();
        sample_tree(v1.path());
        let v2 = tempfile::tempdir().unwrap();
        sample_tree(v2.path());
        std::fs::write(v2.path().join("project.toml"), b"name = \"demo\"\nversion = 2\n").unwrap();
        std::fs::write(v2.path().join("assets/new.txt"), "nuevo ".repeat(5000)).unwrap();

        let (b1, b2) = (build(v1.path()), build(v2.path()));
        let (p1, p2) = (Pack::open(Cursor::new(b1)).unwrap(), Pack::open(Cursor::new(b2.clone())).unwrap());

        let mut patch = Vec::new();
        let st = create_patch(p1.index(), p2.index(), &p2, &mut patch).unwrap();
        assert!(st.chunks_reused > 0 && st.chunks_in_patch > 0);
        assert!((patch.len() as u64) < b2.len() as u64 / 2, "el parche debe ser mucho menor que el pack");

        let (rebuilt, _) = apply_patch(p1.index(), &p1, &patch[..], Vec::new(), small_opts()).unwrap();
        assert_eq!(rebuilt, b2, "aplicar el parche reproduce el pack destino byte a byte");

        // base equivocada → error
        let other = Pack::open(Cursor::new(build(v2.path()))).unwrap();
        assert!(apply_patch(other.index(), &other, &patch[..], Vec::new(), small_opts()).is_err());
        // parche truncado → error
        assert!(apply_patch(p1.index(), &p1, &patch[..patch.len() - 20], Vec::new(), small_opts()).is_err());
    }

    #[test]
    fn works_with_streamed_writer() {
        let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
        w.add_bytes("hello.txt", FileMeta::FILE, b"hola tamila").unwrap();
        let (bytes, _) = w.finish().unwrap();
        let p = Pack::open(Cursor::new(bytes)).unwrap();
        assert_eq!(p.read_file("hello.txt").unwrap(), b"hola tamila");
    }
}
