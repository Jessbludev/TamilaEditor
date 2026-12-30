use std::{io, sync::Arc};
use tamila_fs::{DirEntry, FileSystem, FsError, Metadata, NodeKind, VPath};
type Result<T> = std::result::Result<T, FsError>;
use tamila_vcs_core::{load_blob, read_blob, Manifest, ObjectStore};

/// Un commit como sistema de archivos de solo lectura. Montable en el VFS del editor
/// (`vfs.mount("/history", Arc::new(repo.repo_fs("v1")?))`) sin tocar el working tree.
pub struct RepoFs {
    store: Arc<dyn ObjectStore>,
    manifest: Manifest,
}

impl RepoFs {
    pub fn new(store: Arc<dyn ObjectStore>, manifest: Manifest) -> Self { Self { store, manifest } }
    pub fn manifest(&self) -> &Manifest { &self.manifest }

    fn is_dir(&self, rel: &str) -> bool {
        if rel.is_empty() { return true; }
        let prefix = format!("{rel}/");
        self.manifest.files.range(prefix.clone()..).next().is_some_and(|(k, _)| k.starts_with(&prefix))
    }
}

impl FileSystem for RepoFs {
    fn metadata(&self, p: &VPath) -> Result<Metadata> {
        let rel = p.rel();
        if let Some(e) = self.manifest.files.get(rel) { return Ok(Metadata { kind: NodeKind::File, size: e.size, mtime: 0 }); }
        if self.is_dir(rel) { return Ok(Metadata { kind: NodeKind::Dir, size: 0, mtime: 0 }); }
        Err(FsError::NotFound(p.to_string()))
    }

    fn read(&self, p: &VPath) -> Result<Vec<u8>> {
        let rel = p.rel();
        let Some(e) = self.manifest.files.get(rel) else {
            return Err(if self.is_dir(rel) { FsError::NotAFile(p.to_string()) } else { FsError::NotFound(p.to_string()) });
        };
        let io_err = |e: tamila_vcs_core::VcsError| FsError::Io { path: p.to_string(), source: io::Error::other(e.to_string()) };
        let blob = load_blob(&*self.store, &e.blob).map_err(io_err)?;
        let mut out = Vec::with_capacity(blob.size.min(1 << 28) as usize);
        read_blob(&*self.store, &blob, &mut out).map_err(io_err)?;
        Ok(out)
    }

    fn read_dir(&self, p: &VPath) -> Result<Vec<DirEntry>> {
        let rel = p.rel();
        if self.manifest.files.contains_key(rel) { return Err(FsError::NotADir(p.to_string())); }
        if !self.is_dir(rel) { return Err(FsError::NotFound(p.to_string())); }
        let prefix = if rel.is_empty() { String::new() } else { format!("{rel}/") };
        let mut out: Vec<DirEntry> = Vec::new();
        for (k, e) in self.manifest.files.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)) {
            let rest = &k[prefix.len()..];
            match rest.split_once('/') {
                Some((d, _)) => if out.last().is_none_or(|l| l.name != d) { out.push(DirEntry { name: d.to_string(), kind: NodeKind::Dir, size: 0 }); },
                None => out.push(DirEntry { name: rest.to_string(), kind: NodeKind::File, size: e.size }),
            }
        }
        Ok(out)
    }
}
