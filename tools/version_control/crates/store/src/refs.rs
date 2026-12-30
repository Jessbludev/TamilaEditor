use crate::disk::{fsync_dir, write_atomic};
use std::{fs, io, path::{Path, PathBuf}, sync::Mutex};
use tamila_b3::Hash;
use tamila_vcs_core::{validate_ref_name, RefStore, Result, VcsError};

/// Refs como archivos `<root>/<nombre>` con el hash en hex. Escritura atómica; `compare_and_set` serializado
/// dentro del proceso (entre procesos, proteger con el lock del repo).
pub struct FileRefs {
    root: PathBuf,
    tmp: PathBuf,
    lock: Mutex<()>,
}

impl FileRefs {
    pub fn open(root: impl Into<PathBuf>, tmp: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root, tmp: tmp.into(), lock: Mutex::new(()) })
    }

    fn path(&self, name: &str) -> Result<PathBuf> { validate_ref_name(name)?; Ok(self.root.join(name)) }

    fn read(&self, p: &Path, name: &str) -> Result<Option<Hash>> {
        match fs::read_to_string(p) {
            Ok(s) => Hash::from_hex(s.trim()).map(Some).map_err(|_| VcsError::Malformed(format!("ref {name}: contenido inválido"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            // "a/b" cuando "a" es un archivo: no existe
            Err(e) if e.kind() == io::ErrorKind::NotADirectory => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn walk(&self, dir: &Path, prefix: &str, out: &mut Vec<(String, Hash)>) -> Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let Some(n) = e.file_name().to_str().map(str::to_string) else { continue };
            let name = if prefix.is_empty() { n } else { format!("{prefix}/{n}") };
            if e.file_type()?.is_dir() { self.walk(&e.path(), &name, out)?; }
            else if validate_ref_name(&name).is_ok() {
                if let Some(h) = self.read(&e.path(), &name)? { out.push((name, h)); }
            }
        }
        Ok(())
    }
}

impl RefStore for FileRefs {
    fn get(&self, name: &str) -> Result<Option<Hash>> { let p = self.path(name)?; self.read(&p, name) }

    fn compare_and_set(&self, name: &str, expected: Option<Hash>, new: Option<Hash>) -> Result<bool> {
        let p = self.path(name)?;
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.read(&p, name)? != expected { return Ok(false); }
        match new {
            Some(h) => write_atomic(&self.tmp, &p, format!("{}\n", h.to_hex()).as_bytes(), None)?,
            None => {
                match fs::remove_file(&p) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e.into()) }
                // limpia directorios vacíos hasta la raíz de refs
                let mut dir = p.parent();
                while let Some(d) = dir.filter(|d| *d != self.root) {
                    if fs::remove_dir(d).is_err() { break; }
                    dir = d.parent();
                }
                fsync_dir(&self.root);
            }
        }
        Ok(true)
    }

    fn list(&self, prefix: &str) -> Result<Vec<(String, Hash)>> {
        let mut all = Vec::new();
        self.walk(&self.root, "", &mut all)?;
        all.retain(|(n, _)| n.starts_with(prefix));
        all.sort();
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tamila_b3::hash;

    #[test]
    fn cas_list_delete_and_persistence() {
        let d = tempfile::tempdir().unwrap();
        let mk = || FileRefs::open(d.path().join("refs"), d.path().join("tmp")).unwrap();
        let r = mk();
        let (a, b) = (hash(b"a"), hash(b"b"));
        assert!(r.compare_and_set("heads/main", None, Some(a)).unwrap());
        assert!(!r.compare_and_set("heads/main", None, Some(b)).unwrap());
        assert!(r.compare_and_set("heads/feat/x", None, Some(b)).unwrap());
        assert!(r.compare_and_set("tags/v1", None, Some(a)).unwrap());
        assert_eq!(r.list("heads/").unwrap(), [("heads/feat/x".to_string(), b), ("heads/main".to_string(), a)]);
        assert_eq!(mk().get("heads/main").unwrap(), Some(a), "persistente");
        assert!(!r.compare_and_set("heads/main", Some(b), Some(b)).unwrap());
        assert!(r.compare_and_set("heads/main", Some(a), Some(b)).unwrap());
        assert!(r.compare_and_set("heads/feat/x", Some(b), None).unwrap());
        assert!(!d.path().join("refs/heads/feat").exists(), "directorio vacío eliminado");
        assert_eq!(r.get("heads/feat/x").unwrap(), None);
        assert_eq!(r.get("heads/feat").unwrap(), None);
        assert!(r.compare_and_set("heads/none", None, None).unwrap(), "borrar lo inexistente con expected=None");
    }

    #[test]
    fn rejects_traversal_and_bad_content() {
        let d = tempfile::tempdir().unwrap();
        let r = FileRefs::open(d.path().join("refs"), d.path().join("tmp")).unwrap();
        for bad in ["../x", "/abs", "a/../b", ".hidden", "x.lock"] {
            assert!(r.get(bad).is_err() && r.compare_and_set(bad, None, Some(hash(b"x"))).is_err(), "{bad}");
        }
        fs::write(d.path().join("refs/corrupto"), "no es un hash").unwrap();
        assert!(r.get("corrupto").is_err());
        assert!(r.list("").is_err(), "un ref corrupto se informa, no se ignora en silencio");
    }
}
