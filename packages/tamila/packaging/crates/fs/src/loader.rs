//! `PackFs` (pack .tpk como FileSystem) y `Loader` (carga de assets con caché).
use crate::{fs::{DirEntry, FileSystem, FsError, Metadata, NodeKind, Result}, location::VPath};
use std::{collections::{HashMap, VecDeque}, fs::File, io::{Read, Seek}, path::Path, sync::{Arc, Mutex, MutexGuard}};
use tamila_format::EntryKind;
use tamila_unpack::Pack;

/// Un pack montable. Solo lectura.
pub struct PackFs<R> {
    pack: Pack<R>,
}
impl<R: Read + Seek> PackFs<R> {
    pub fn new(pack: Pack<R>) -> Self { Self { pack } }
    pub fn pack(&self) -> &Pack<R> { &self.pack }
}
impl PackFs<File> {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> { Ok(Self::new(Pack::open_path(path)?)) }
}

fn map_err(p: &VPath, e: tamila_unpack::UnpackError) -> FsError {
    match e {
        tamila_unpack::UnpackError::NotFound(_) => FsError::NotFound(p.to_string()),
        tamila_unpack::UnpackError::NotAFile(_) => FsError::NotAFile(p.to_string()),
        e => FsError::Pack(e),
    }
}

impl<R: Read + Seek + Send> FileSystem for PackFs<R> {
    fn metadata(&self, p: &VPath) -> Result<Metadata> {
        if p.is_root() { return Ok(Metadata { kind: NodeKind::Dir, size: 0, mtime: 0 }); }
        let e = self.pack.entry(p.rel()).map_err(|e| map_err(p, e))?;
        Ok(Metadata { kind: if e.kind == EntryKind::Dir { NodeKind::Dir } else { NodeKind::File }, size: e.size, mtime: e.mtime })
    }
    fn read(&self, p: &VPath) -> Result<Vec<u8>> { self.pack.read_file(p.rel()).map_err(|e| map_err(p, e)) }
    fn read_dir(&self, p: &VPath) -> Result<Vec<DirEntry>> {
        if !p.is_root() && self.pack.entry(p.rel()).map_err(|e| map_err(p, e))?.kind == EntryKind::File {
            return Err(FsError::NotADir(p.to_string()));
        }
        let list = self.pack.list_dir(p.rel()).map_err(|e| map_err(p, e))?;
        Ok(list
            .into_iter()
            .map(|e| DirEntry {
                name: e.path.rsplit('/').next().unwrap_or(&e.path).to_string(),
                kind: if e.kind == EntryKind::Dir { NodeKind::Dir } else { NodeKind::File },
                size: e.size,
            })
            .collect())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssetKind { Texture, Model, Audio, Shader, Scene, Script, Data, Unknown }
impl AssetKind {
    pub fn from_path(p: &VPath) -> Self {
        match p.extension().map(str::to_ascii_lowercase).as_deref() {
            Some("png" | "jpg" | "jpeg" | "ktx2" | "dds" | "hdr" | "webp") => Self::Texture,
            Some("gltf" | "glb" | "vrm" | "obj" | "fbx") => Self::Model,
            Some("wav" | "ogg" | "flac" | "mp3" | "opus") => Self::Audio,
            Some("wgsl" | "glsl" | "hlsl" | "spv") => Self::Shader,
            Some("scene" | "tscn") => Self::Scene,
            Some("zig" | "lua" | "wasm") => Self::Script,
            Some("json" | "toml" | "ron" | "yaml" | "yml" | "txt" | "md") => Self::Data,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoaderStats { pub hits: u64, pub misses: u64, pub cached_bytes: usize }

struct Cache { cap: usize, used: usize, map: HashMap<VPath, Arc<[u8]>>, order: VecDeque<VPath>, hits: u64, misses: u64 }

/// Cargador de assets con caché LRU acotada en bytes. Las escrituras hechas a través del
/// `Loader` invalidan su entrada; para cambios externos usar `invalidate`.
pub struct Loader {
    fs: Arc<dyn FileSystem>,
    cache: Mutex<Cache>,
}
impl Loader {
    pub fn new(fs: Arc<dyn FileSystem>, cache_bytes: usize) -> Self {
        Self { fs, cache: Mutex::new(Cache { cap: cache_bytes, used: 0, map: HashMap::new(), order: VecDeque::new(), hits: 0, misses: 0 }) }
    }
    fn lock(&self) -> MutexGuard<'_, Cache> { self.cache.lock().unwrap_or_else(|e| e.into_inner()) }

    pub fn load_bytes(&self, p: &VPath) -> Result<Arc<[u8]>> {
        {
            let mut c = self.lock();
            if let Some(v) = c.map.get(p).cloned() {
                c.hits += 1;
                if let Some(i) = c.order.iter().position(|x| x == p) { c.order.remove(i); }
                c.order.push_back(p.clone());
                return Ok(v);
            }
            c.misses += 1;
        }
        let data: Arc<[u8]> = self.fs.read(p)?.into();
        let mut c = self.lock();
        if data.len() <= c.cap && !c.map.contains_key(p) {
            c.used += data.len();
            c.map.insert(p.clone(), data.clone());
            c.order.push_back(p.clone());
            while c.used > c.cap {
                let Some(old) = c.order.pop_front() else { break };
                if let Some(v) = c.map.remove(&old) { c.used -= v.len(); }
            }
        }
        Ok(data)
    }

    pub fn load_string(&self, p: &VPath) -> Result<String> {
        String::from_utf8(self.load_bytes(p)?.to_vec()).map_err(|_| FsError::InvalidPath(format!("{p}: no es UTF-8")))
    }

    /// Carga y parsea con una función del llamador (el error del parser se devuelve como `String`).
    pub fn load_with<T>(&self, p: &VPath, parse: impl FnOnce(&[u8]) -> std::result::Result<T, String>) -> Result<std::result::Result<T, String>> {
        Ok(parse(&self.load_bytes(p)?))
    }

    pub fn write(&self, p: &VPath, data: &[u8]) -> Result<()> {
        self.fs.write(p, data)?;
        self.invalidate(p);
        Ok(())
    }

    pub fn invalidate(&self, p: &VPath) {
        let mut c = self.lock();
        if let Some(v) = c.map.remove(p) { c.used -= v.len(); }
        c.order.retain(|x| x != p);
    }
    pub fn clear(&self) { let mut c = self.lock(); c.map.clear(); c.order.clear(); c.used = 0; }
    pub fn stats(&self) -> LoaderStats { let c = self.lock(); LoaderStats { hits: c.hits, misses: c.misses, cached_bytes: c.used } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fs::MemFs, vfs::Vfs};
    use std::io::Cursor;
    use tamila_compressor::{FileMeta, PackOptions, PackWriter};
    fn p(s: &str) -> VPath { VPath::parse(s).unwrap() }

    fn sample_pack() -> PackFs<Cursor<Vec<u8>>> {
        let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
        w.add_bytes("textures/a.png", FileMeta::FILE, &[1u8; 5000]).unwrap();
        w.add_bytes("shaders/main.wgsl", FileMeta::FILE, b"fn main() {}").unwrap();
        let (bytes, _) = w.finish().unwrap();
        PackFs::new(Pack::open(Cursor::new(bytes)).unwrap())
    }

    #[test]
    fn packfs_as_filesystem() {
        let fs = sample_pack();
        assert_eq!(fs.read(&p("/shaders/main.wgsl")).unwrap(), b"fn main() {}");
        let root: Vec<_> = fs.read_dir(&VPath::root()).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(root, ["shaders", "textures"]);
        assert_eq!(fs.metadata(&p("/textures/a.png")).unwrap().size, 5000);
        assert!(fs.read(&p("/textures")).is_err());
        assert!(matches!(fs.read_dir(&p("/shaders/main.wgsl")), Err(FsError::NotADir(_))));
        assert!(fs.read(&p("/none")).unwrap_err().is_not_found());
    }

    #[test]
    fn pack_mounted_under_overlay_and_loader_cache() {
        let vfs = Arc::new(Vfs::new());
        vfs.mount("/engine", Arc::new(sample_pack())).unwrap();
        let user = Arc::new(MemFs::new());
        vfs.mount("/engine", user.clone()).unwrap(); // el usuario sobreescribe archivos del pack
        let loader = Loader::new(vfs, 1 << 20);
        let a = loader.load_bytes(&p("/engine/shaders/main.wgsl")).unwrap();
        assert_eq!(&*a, b"fn main() {}");
        loader.load_bytes(&p("/engine/shaders/main.wgsl")).unwrap();
        assert_eq!(loader.stats().hits, 1);
        loader.write(&p("/engine/shaders/main.wgsl"), b"custom").unwrap();
        assert_eq!(loader.load_string(&p("/engine/shaders/main.wgsl")).unwrap(), "custom");
        assert_eq!(user.read(&p("/shaders/main.wgsl")).unwrap(), b"custom");
        let parsed = loader.load_with(&p("/engine/shaders/main.wgsl"), |b| Ok::<_, String>(b.len())).unwrap();
        assert_eq!(parsed, Ok(6));
    }

    #[test]
    fn cache_is_bounded() {
        let big = vec![0u8; 400];
        let fs = Arc::new(MemFs::with_files([("/a", &big[..]), ("/b", &big[..]), ("/c", &big[..])]));
        let l = Loader::new(fs, 1000);
        for n in ["/a", "/b", "/c"] { l.load_bytes(&p(n)).unwrap(); }
        assert!(l.stats().cached_bytes <= 1000);
        assert_eq!(AssetKind::from_path(&p("/x/Tex.PNG")), AssetKind::Texture);
        assert_eq!(AssetKind::from_path(&p("/x/noext")), AssetKind::Unknown);
    }
}
