//! Trait `FileSystem` y backends: directorio real (`OsFs`) y memoria (`MemFs`).
use crate::location::VPath;
use std::{collections::BTreeMap, io, path::PathBuf, sync::RwLock};

#[derive(Debug, thiserror::Error)]
pub enum FsError {
    #[error("no existe: {0}")]
    NotFound(String),
    #[error("{0} no es un archivo")]
    NotAFile(String),
    #[error("{0} no es un directorio")]
    NotADir(String),
    #[error("{0} ya existe")]
    Exists(String),
    #[error("sistema de archivos de solo lectura")]
    ReadOnly,
    #[error("ruta inválida: {0:?}")]
    InvalidPath(String),
    #[error("ruta insegura (symlink): {0}")]
    Unsafe(String),
    #[error("E/S en {path}: {source}")]
    Io { path: String, source: io::Error },
    #[error("pack: {0}")]
    Pack(#[from] tamila_unpack::UnpackError),
}
pub type Result<T> = std::result::Result<T, FsError>;

impl FsError {
    pub fn is_not_found(&self) -> bool { matches!(self, FsError::NotFound(_)) }
    pub(crate) fn io(path: &VPath, e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::NotFound { FsError::NotFound(path.to_string()) } else { FsError::Io { path: path.to_string(), source: e } }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind { File, Dir }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metadata {
    pub kind: NodeKind,
    pub size: u64,
    /// Segundos Unix; 0 si se desconoce.
    pub mtime: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub kind: NodeKind,
    pub size: u64,
}

pub trait FileSystem: Send + Sync {
    fn metadata(&self, path: &VPath) -> Result<Metadata>;
    fn read(&self, path: &VPath) -> Result<Vec<u8>>;
    fn read_dir(&self, path: &VPath) -> Result<Vec<DirEntry>>;
    fn exists(&self, path: &VPath) -> bool { self.metadata(path).is_ok() }
    fn is_writable(&self) -> bool { false }
    fn write(&self, _path: &VPath, _data: &[u8]) -> Result<()> { Err(FsError::ReadOnly) }
    fn create_dir_all(&self, _path: &VPath) -> Result<()> { Err(FsError::ReadOnly) }
    fn remove_file(&self, _path: &VPath) -> Result<()> { Err(FsError::ReadOnly) }
}

/// Directorio real expuesto como raíz virtual. Nunca sigue symlinks.
pub struct OsFs {
    root: PathBuf,
    writable: bool,
}

impl OsFs {
    pub fn new(root: impl Into<PathBuf>, writable: bool) -> io::Result<Self> {
        Ok(Self { root: root.into().canonicalize()?, writable })
    }
    pub fn root(&self) -> &std::path::Path { &self.root }

    fn real(&self, p: &VPath) -> Result<PathBuf> {
        let mut out = self.root.clone();
        for c in p.components() {
            out.push(c);
            if let Ok(md) = std::fs::symlink_metadata(&out) {
                if md.file_type().is_symlink() { return Err(FsError::Unsafe(p.to_string())); }
            }
        }
        Ok(out)
    }
    fn meta_of(md: &std::fs::Metadata) -> Metadata {
        let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        Metadata { kind: if md.is_dir() { NodeKind::Dir } else { NodeKind::File }, size: if md.is_dir() { 0 } else { md.len() }, mtime }
    }
}

impl FileSystem for OsFs {
    fn metadata(&self, p: &VPath) -> Result<Metadata> {
        std::fs::symlink_metadata(self.real(p)?).map(|m| Self::meta_of(&m)).map_err(|e| FsError::io(p, e))
    }
    fn read(&self, p: &VPath) -> Result<Vec<u8>> {
        let real = self.real(p)?;
        if real.is_dir() { return Err(FsError::NotAFile(p.to_string())); }
        std::fs::read(real).map_err(|e| FsError::io(p, e))
    }
    fn read_dir(&self, p: &VPath) -> Result<Vec<DirEntry>> {
        let real = self.real(p)?;
        let mut out = Vec::new();
        for ent in std::fs::read_dir(&real).map_err(|e| if real.is_file() { FsError::NotADir(p.to_string()) } else { FsError::io(p, e) })? {
            let ent = ent.map_err(|e| FsError::io(p, e))?;
            let md = ent.metadata().map_err(|e| FsError::io(p, e))?;
            if md.file_type().is_symlink() { continue; }
            let Ok(name) = ent.file_name().into_string() else { continue };
            let m = Self::meta_of(&md);
            out.push(DirEntry { name, kind: m.kind, size: m.size });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }
    fn is_writable(&self) -> bool { self.writable }
    fn write(&self, p: &VPath, data: &[u8]) -> Result<()> {
        if !self.writable { return Err(FsError::ReadOnly); }
        let real = self.real(p)?;
        if let Some(parent) = real.parent() { std::fs::create_dir_all(parent).map_err(|e| FsError::io(p, e))?; }
        // escritura atómica: temporal en el mismo directorio + rename
        let tmp = real.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&tmp, data).map_err(|e| FsError::io(p, e))?;
        std::fs::rename(&tmp, &real).map_err(|e| { let _ = std::fs::remove_file(&tmp); FsError::io(p, e) })
    }
    fn create_dir_all(&self, p: &VPath) -> Result<()> {
        if !self.writable { return Err(FsError::ReadOnly); }
        std::fs::create_dir_all(self.real(p)?).map_err(|e| FsError::io(p, e))
    }
    fn remove_file(&self, p: &VPath) -> Result<()> {
        if !self.writable { return Err(FsError::ReadOnly); }
        std::fs::remove_file(self.real(p)?).map_err(|e| FsError::io(p, e))
    }
}

/// FS en memoria (tests, capas temporales, previews).
#[derive(Default)]
pub struct MemFs {
    files: RwLock<BTreeMap<String, Vec<u8>>>,
}
impl MemFs {
    pub fn new() -> Self { Self::default() }
    pub fn with_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let m = Self::new();
        for (p, d) in files { m.files.write().unwrap().insert(VPath::parse(p).unwrap().to_string(), d.to_vec()); }
        m
    }
    fn is_dir(files: &BTreeMap<String, Vec<u8>>, p: &VPath) -> bool {
        p.is_root() || files.keys().any(|k| k.len() > p.as_str().len() && k.starts_with(p.as_str()) && k.as_bytes()[p.as_str().len()] == b'/')
    }
}
impl FileSystem for MemFs {
    fn metadata(&self, p: &VPath) -> Result<Metadata> {
        let f = self.files.read().unwrap();
        if let Some(d) = f.get(p.as_str()) { return Ok(Metadata { kind: NodeKind::File, size: d.len() as u64, mtime: 0 }); }
        if Self::is_dir(&f, p) { return Ok(Metadata { kind: NodeKind::Dir, size: 0, mtime: 0 }); }
        Err(FsError::NotFound(p.to_string()))
    }
    fn read(&self, p: &VPath) -> Result<Vec<u8>> {
        let f = self.files.read().unwrap();
        match f.get(p.as_str()) {
            Some(d) => Ok(d.clone()),
            None if Self::is_dir(&f, p) => Err(FsError::NotAFile(p.to_string())),
            None => Err(FsError::NotFound(p.to_string())),
        }
    }
    fn read_dir(&self, p: &VPath) -> Result<Vec<DirEntry>> {
        let f = self.files.read().unwrap();
        if f.contains_key(p.as_str()) { return Err(FsError::NotADir(p.to_string())); }
        if !Self::is_dir(&f, p) { return Err(FsError::NotFound(p.to_string())); }
        let prefix = if p.is_root() { "/".to_string() } else { format!("{}/", p.as_str()) };
        let mut out: BTreeMap<String, DirEntry> = BTreeMap::new();
        for (k, d) in f.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)) {
            let rest = &k[prefix.len()..];
            match rest.split_once('/') {
                Some((dir, _)) => { out.entry(dir.to_string()).or_insert(DirEntry { name: dir.to_string(), kind: NodeKind::Dir, size: 0 }); }
                None => { out.insert(rest.to_string(), DirEntry { name: rest.to_string(), kind: NodeKind::File, size: d.len() as u64 }); }
            }
        }
        Ok(out.into_values().collect())
    }
    fn is_writable(&self) -> bool { true }
    fn write(&self, p: &VPath, data: &[u8]) -> Result<()> {
        if p.is_root() { return Err(FsError::NotAFile(p.to_string())); }
        let mut f = self.files.write().unwrap();
        if Self::is_dir(&f, p) { return Err(FsError::NotAFile(p.to_string())); }
        f.insert(p.to_string(), data.to_vec());
        Ok(())
    }
    fn create_dir_all(&self, _p: &VPath) -> Result<()> { Ok(()) } // los directorios son implícitos
    fn remove_file(&self, p: &VPath) -> Result<()> {
        self.files.write().unwrap().remove(p.as_str()).map(|_| ()).ok_or_else(|| FsError::NotFound(p.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(s: &str) -> VPath { VPath::parse(s).unwrap() }

    #[test]
    fn osfs_rw_and_listing() {
        let d = tempfile::tempdir().unwrap();
        let fs = OsFs::new(d.path(), true).unwrap();
        fs.write(&p("/a/b/c.txt"), b"hola").unwrap();
        assert_eq!(fs.read(&p("/a/b/c.txt")).unwrap(), b"hola");
        assert_eq!(fs.metadata(&p("/a")).unwrap().kind, NodeKind::Dir);
        assert_eq!(fs.read_dir(&p("/a/b")).unwrap(), [DirEntry { name: "c.txt".into(), kind: NodeKind::File, size: 4 }]);
        assert!(fs.read(&p("/a")).is_err());
        assert!(fs.read(&p("/nope")).unwrap_err().is_not_found());
        assert!(matches!(fs.read_dir(&p("/a/b/c.txt")), Err(FsError::NotADir(_))));
        fs.remove_file(&p("/a/b/c.txt")).unwrap();
        assert!(!fs.exists(&p("/a/b/c.txt")));
        assert!(matches!(OsFs::new(d.path(), false).unwrap().write(&p("/x"), b"1"), Err(FsError::ReadOnly)));
    }
    #[cfg(unix)]
    #[test]
    fn osfs_refuses_symlinks() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"s").unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join("link")).unwrap();
        let fs = OsFs::new(d.path(), true).unwrap();
        assert!(matches!(fs.read(&p("/link/secret")), Err(FsError::Unsafe(_))));
        assert!(matches!(fs.write(&p("/link/new"), b"x"), Err(FsError::Unsafe(_))));
        assert!(fs.read_dir(&VPath::root()).unwrap().is_empty(), "los symlinks no se listan");
    }
    #[test]
    fn memfs_behaves_like_a_fs() {
        let fs = MemFs::with_files([("/a/x.txt", &b"1"[..]), ("/a/sub/y.txt", b"22"), ("/z", b"")]);
        let names: Vec<_> = fs.read_dir(&p("/a")).unwrap().into_iter().map(|e| (e.name, e.kind)).collect();
        assert_eq!(names, [("sub".to_string(), NodeKind::Dir), ("x.txt".to_string(), NodeKind::File)]);
        assert_eq!(fs.read_dir(&VPath::root()).unwrap().len(), 2);
        assert!(fs.read(&p("/a")).is_err());
        fs.write(&p("/new/f"), b"n").unwrap();
        assert!(fs.write(&p("/a"), b"n").is_err());
        assert_eq!(fs.metadata(&p("/new")).unwrap().kind, NodeKind::Dir);
    }
}
