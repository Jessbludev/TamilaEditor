//! VFS con montajes superpuestos: gana el punto de montaje más específico y,
//! a igual punto, el montaje más reciente (overlay).
use crate::{fs::{DirEntry, FileSystem, FsError, Metadata, NodeKind, Result}, location::VPath};
use std::{collections::BTreeMap, sync::{Arc, RwLock}};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MountId(u64);

struct Mount {
    id: MountId,
    point: VPath,
    fs: Arc<dyn FileSystem>,
}

#[derive(Default)]
pub struct Vfs {
    mounts: RwLock<Vec<Mount>>,
    next: RwLock<u64>,
}

impl Vfs {
    pub fn new() -> Self { Self::default() }

    pub fn mount(&self, point: &str, fs: Arc<dyn FileSystem>) -> Result<MountId> {
        let point = VPath::parse(point)?;
        let mut n = self.next.write().unwrap();
        *n += 1;
        let id = MountId(*n);
        self.mounts.write().unwrap().push(Mount { id, point, fs });
        Ok(id)
    }
    pub fn unmount(&self, id: MountId) -> bool {
        let mut m = self.mounts.write().unwrap();
        let before = m.len();
        m.retain(|x| x.id != id);
        m.len() != before
    }
    pub fn mount_points(&self) -> Vec<(MountId, VPath)> {
        self.mounts.read().unwrap().iter().map(|m| (m.id, m.point.clone())).collect()
    }

    /// Candidatos en orden de prioridad: (fs, ruta relativa al montaje).
    fn candidates(&self, path: &VPath) -> Vec<(Arc<dyn FileSystem>, VPath)> {
        let m = self.mounts.read().unwrap();
        let mut c: Vec<(&Mount, VPath)> = m.iter().filter_map(|x| path.strip_prefix(&x.point).map(|inner| (x, inner))).collect();
        c.sort_by(|a, b| b.0.point.as_str().len().cmp(&a.0.point.as_str().len()).then(b.0.id.0.cmp(&a.0.id.0)));
        c.into_iter().map(|(x, inner)| (x.fs.clone(), inner)).collect()
    }

    /// Nombres de hijos sintéticos: puntos de montaje que cuelgan por debajo de `path`.
    fn virtual_children(&self, path: &VPath) -> Vec<String> {
        let m = self.mounts.read().unwrap();
        let mut out: Vec<String> = m
            .iter()
            .filter(|x| x.point != *path && x.point.starts_with(path))
            .filter_map(|x| x.point.strip_prefix(path)?.components().next().map(str::to_string))
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

impl FileSystem for Vfs {
    fn metadata(&self, path: &VPath) -> Result<Metadata> {
        for (fs, inner) in self.candidates(path) {
            match fs.metadata(&inner) {
                Ok(m) => return Ok(m),
                Err(e) if e.is_not_found() || matches!(e, FsError::NotADir(_)) => {}
                Err(e) => return Err(e),
            }
        }
        if !self.virtual_children(path).is_empty() { return Ok(Metadata { kind: NodeKind::Dir, size: 0, mtime: 0 }); }
        Err(FsError::NotFound(path.to_string()))
    }

    fn read(&self, path: &VPath) -> Result<Vec<u8>> {
        for (fs, inner) in self.candidates(path) {
            match fs.read(&inner) {
                Ok(d) => return Ok(d),
                Err(e) if e.is_not_found() => {}
                Err(e) => return Err(e),
            }
        }
        Err(FsError::NotFound(path.to_string()))
    }

    fn read_dir(&self, path: &VPath) -> Result<Vec<DirEntry>> {
        let mut merged: BTreeMap<String, DirEntry> = BTreeMap::new();
        let mut found = false;
        for (fs, inner) in self.candidates(path) {
            match fs.read_dir(&inner) {
                Ok(list) => { found = true; for e in list { merged.entry(e.name.clone()).or_insert(e); } }
                Err(e) if e.is_not_found() || matches!(e, FsError::NotADir(_)) => {}
                Err(e) => return Err(e),
            }
        }
        for name in self.virtual_children(path) {
            found = true;
            merged.entry(name.clone()).or_insert(DirEntry { name, kind: NodeKind::Dir, size: 0 });
        }
        if !found { return Err(FsError::NotFound(path.to_string())); }
        Ok(merged.into_values().collect())
    }

    fn is_writable(&self) -> bool { self.mounts.read().unwrap().iter().any(|m| m.fs.is_writable()) }

    fn write(&self, path: &VPath, data: &[u8]) -> Result<()> {
        for (fs, inner) in self.candidates(path) {
            if fs.is_writable() { return fs.write(&inner, data); }
        }
        Err(FsError::ReadOnly)
    }
    fn create_dir_all(&self, path: &VPath) -> Result<()> {
        for (fs, inner) in self.candidates(path) {
            if fs.is_writable() { return fs.create_dir_all(&inner); }
        }
        Err(FsError::ReadOnly)
    }
    fn remove_file(&self, path: &VPath) -> Result<()> {
        for (fs, inner) in self.candidates(path) {
            if fs.is_writable() { return fs.remove_file(&inner); }
        }
        Err(FsError::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::MemFs;
    fn p(s: &str) -> VPath { VPath::parse(s).unwrap() }
    fn mem(files: &[(&str, &str)]) -> Arc<MemFs> { Arc::new(MemFs::with_files(files.iter().map(|(a, b)| (*a, b.as_bytes())))) }

    #[test]
    fn overlay_priority_and_fallthrough() {
        let v = Vfs::new();
        v.mount("/", mem(&[("/a.txt", "base"), ("/only_base", "b")])).unwrap();
        v.mount("/", mem(&[("/a.txt", "overlay")])).unwrap();
        assert_eq!(v.read(&p("/a.txt")).unwrap(), b"overlay");
        assert_eq!(v.read(&p("/only_base")).unwrap(), b"b");
        assert!(v.read(&p("/missing")).unwrap_err().is_not_found());
        let names: Vec<_> = v.read_dir(&VPath::root()).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["a.txt", "only_base"]);
    }
    #[test]
    fn nested_mounts_and_virtual_dirs() {
        let v = Vfs::new();
        v.mount("/project", mem(&[("/x", "1")])).unwrap();
        let id = v.mount("/engine/builtin", mem(&[("/shader.wgsl", "s")])).unwrap();
        assert_eq!(v.read(&p("/engine/builtin/shader.wgsl")).unwrap(), b"s");
        assert_eq!(v.metadata(&p("/engine")).unwrap().kind, NodeKind::Dir);
        let root: Vec<_> = v.read_dir(&VPath::root()).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(root, ["engine", "project"]);
        assert_eq!(v.read_dir(&p("/engine")).unwrap()[0].name, "builtin");
        assert!(v.unmount(id));
        assert!(v.metadata(&p("/engine")).unwrap_err().is_not_found());
        assert!(!v.unmount(id));
    }
    #[test]
    fn writes_go_to_first_writable_layer() {
        struct Ro(Arc<MemFs>);
        impl FileSystem for Ro {
            fn metadata(&self, p: &VPath) -> Result<Metadata> { self.0.metadata(p) }
            fn read(&self, p: &VPath) -> Result<Vec<u8>> { self.0.read(p) }
            fn read_dir(&self, p: &VPath) -> Result<Vec<DirEntry>> { self.0.read_dir(p) }
        }
        let v = Vfs::new();
        let rw = mem(&[]);
        v.mount("/", rw.clone()).unwrap();
        v.mount("/", Arc::new(Ro(mem(&[("/base", "b")])))).unwrap(); // capa superior de solo lectura
        v.write(&p("/save.txt"), b"data").unwrap();
        assert_eq!(rw.read(&p("/save.txt")).unwrap(), b"data");
        assert_eq!(v.read(&p("/base")).unwrap(), b"b");
        let ro_only = Vfs::new();
        ro_only.mount("/", Arc::new(Ro(mem(&[])))).unwrap();
        assert!(matches!(ro_only.write(&p("/x"), b""), Err(FsError::ReadOnly)));
    }
}
