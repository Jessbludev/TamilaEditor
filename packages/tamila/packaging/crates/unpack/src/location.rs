use crate::types::{Result, UnpackError};
use std::path::{Path, PathBuf};
use tamila_format::{validate_path, Entry, Index};

/// Normaliza una ruta de consulta: acepta `/a/b`, `./a//b/`; rechaza `..`. "" = raíz.
pub fn normalize(p: &str) -> Result<String> {
    let mut parts = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => return Err(UnsafePathErr(p)),
            c => parts.push(c),
        }
    }
    let n = parts.join("/");
    if !n.is_empty() { validate_path(&n)?; }
    Ok(n)
}
#[allow(non_snake_case)]
fn UnsafePathErr(p: &str) -> UnpackError { UnpackError::UnsafePath(p.to_string()) }

/// Hijos directos de `dir` ("" = raíz).
pub fn children<'a>(idx: &'a Index, dir: &str) -> Vec<&'a Entry> {
    let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
    let start = idx.entries.partition_point(|e| e.path.as_str() < prefix.as_str());
    idx.entries[start..]
        .iter()
        .take_while(|e| e.path.starts_with(&prefix))
        .filter(|e| !e.path[prefix.len()..].contains('/'))
        .collect()
}

/// Une `rel` bajo `dest` garantizando que no se sale de `dest` ni se atraviesa un symlink.
pub fn safe_join(dest: &Path, rel: &str) -> Result<PathBuf> {
    validate_path(rel)?;
    let mut p = dest.to_path_buf();
    for comp in rel.split('/') {
        p.push(comp);
        if let Ok(md) = std::fs::symlink_metadata(&p) {
            if md.file_type().is_symlink() { return Err(UnpackError::UnsafePath(rel.to_string())); }
        }
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tamila_format::{EntryKind, Entry};
    fn e(p: &str) -> Entry {
        Entry { path: p.into(), kind: EntryKind::Dir, mode: 0, mtime: 0, size: 0, content_hash: tamila_b3::Hash::ZERO, chunks: vec![] }
    }
    #[test]
    fn normalize_cases() {
        assert_eq!(normalize("/a//b/./c/").unwrap(), "a/b/c");
        assert_eq!(normalize("").unwrap(), "");
        assert!(normalize("a/../b").is_err());
        assert!(normalize("a\\b").is_err());
    }
    #[test]
    fn direct_children_only() {
        let idx = Index { entries: vec![e("a"), e("a/b"), e("a/b/c"), e("a/d"), e("a-x"), e("z")] };
        let names = |d: &str| children(&idx, d).iter().map(|x| x.path.clone()).collect::<Vec<_>>();
        assert_eq!(names(""), ["a", "a-x", "z"]);
        assert_eq!(names("a"), ["a/b", "a/d"]);
        assert!(names("z").is_empty());
    }
    #[test]
    fn safe_join_rejects_traversal_and_symlinks() {
        let d = tempfile::tempdir().unwrap();
        assert!(safe_join(d.path(), "../x").is_err());
        assert!(safe_join(d.path(), "/etc/passwd").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp", d.path().join("link")).unwrap();
            assert!(safe_join(d.path(), "link/evil").is_err());
        }
        assert!(safe_join(d.path(), "ok/file").is_ok());
    }
}
