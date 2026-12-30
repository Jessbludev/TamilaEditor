use crate::{Error, Result};
use std::collections::BTreeSet;
use tamila_b3::Hash;
use tamila_format::{validate_path, Entry, EntryKind, Index};

/// Acumula entradas y produce un `Index` ordenado, sin duplicados y con
/// directorios intermedios implícitos.
#[derive(Default)]
pub struct IndexBuilder {
    entries: Vec<Entry>,
}

impl IndexBuilder {
    pub fn new() -> Self { Self::default() }
    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }
    pub fn push(&mut self, e: Entry) -> Result<()> {
        validate_path(&e.path)?;
        self.entries.push(e);
        Ok(())
    }

    pub fn build(mut self) -> Result<Index> {
        self.entries.sort_by(|a, b| a.path.cmp(&b.path));
        if let Some(w) = self.entries.windows(2).find(|w| w[0].path == w[1].path) {
            return Err(Error::Duplicate(w[0].path.clone()));
        }
        let files: BTreeSet<&str> = self.entries.iter().filter(|e| e.kind == EntryKind::File).map(|e| e.path.as_str()).collect();
        let mut dirs: BTreeSet<String> = self.entries.iter().filter(|e| e.kind == EntryKind::Dir).map(|e| e.path.clone()).collect();
        let mut missing = BTreeSet::new();
        for e in &self.entries {
            let mut p = e.path.as_str();
            while let Some(i) = p.rfind('/') {
                p = &p[..i];
                if files.contains(p) { return Err(Error::PathConflict(p.to_string())); }
                if !dirs.contains(p) { missing.insert(p.to_string()); dirs.insert(p.to_string()); }
            }
        }
        for d in missing {
            self.entries.push(Entry { path: d, kind: EntryKind::Dir, mode: 0o755, mtime: 0, size: 0, content_hash: Hash::ZERO, chunks: vec![] });
        }
        self.entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Index { entries: self.entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(p: &str) -> Entry {
        Entry { path: p.into(), kind: EntryKind::File, mode: 0o644, mtime: 0, size: 0, content_hash: tamila_b3::hash(b""), chunks: vec![] }
    }
    #[test]
    fn sorts_and_adds_parent_dirs() {
        let mut b = IndexBuilder::new();
        b.push(file("z/y/x.txt")).unwrap();
        b.push(file("a.txt")).unwrap();
        let idx = b.build().unwrap();
        let paths: Vec<_> = idx.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "z", "z/y", "z/y/x.txt"]);
    }
    #[test]
    fn rejects_duplicates_and_conflicts() {
        let mut b = IndexBuilder::new();
        b.push(file("a")).unwrap();
        b.push(file("a")).unwrap();
        assert!(matches!(b.build(), Err(Error::Duplicate(_))));
        let mut b = IndexBuilder::new();
        b.push(file("a")).unwrap();
        b.push(file("a/b")).unwrap();
        assert!(matches!(b.build(), Err(Error::PathConflict(_))));
        assert!(IndexBuilder::new().push(file("../x")).is_err());
    }
}
