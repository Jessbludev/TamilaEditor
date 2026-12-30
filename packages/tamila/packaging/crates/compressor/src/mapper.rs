//! Recorrido determinista de un directorio hacia rutas relativas del pack.
use std::{io, path::{Path, PathBuf}};
use tamila_format::EntryKind;

#[derive(Debug, Clone, Default)]
pub struct MapOptions {
    /// Patrones: `nombre` (cualquier componente), `*.ext`, o `dir/` (solo directorios).
    pub ignore: Vec<String>,
}
impl MapOptions {
    pub fn ignoring<I: IntoIterator<Item = S>, S: Into<String>>(pats: I) -> Self {
        Self { ignore: pats.into_iter().map(Into::into).collect() }
    }
    fn is_ignored(&self, name: &str, is_dir: bool) -> bool {
        self.ignore.iter().any(|p| {
            if let Some(d) = p.strip_suffix('/') { is_dir && d == name }
            else if let Some(ext) = p.strip_prefix("*.") { !is_dir && name.len() > ext.len() + 1 && name.ends_with(&format!(".{ext}")) }
            else { p == name }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedItem {
    pub rel: String,
    pub abs: PathBuf,
    pub kind: EntryKind,
}

/// Lista archivos y directorios bajo `root`, ordenados por ruta. Los symlinks se omiten
/// (evita escapes del árbol y ciclos).
pub fn map_dir(root: &Path, opts: &MapOptions) -> io::Result<Vec<MappedItem>> {
    let mut out = Vec::new();
    walk(root, "", opts, &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, opts: &MapOptions, out: &mut Vec<MappedItem>) -> io::Result<()> {
    for ent in std::fs::read_dir(dir)? {
        let ent = ent?;
        let ft = ent.file_type()?;
        if ft.is_symlink() { continue; }
        let name = ent.file_name().into_string().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "nombre no UTF-8"))?;
        if opts.is_ignored(&name, ft.is_dir()) { continue; }
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if ft.is_dir() {
            out.push(MappedItem { rel: rel.clone(), abs: ent.path(), kind: EntryKind::Dir });
            walk(&ent.path(), &rel, opts, out)?;
        } else if ft.is_file() {
            out.push(MappedItem { rel, abs: ent.path(), kind: EntryKind::File });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_sorted_and_ignores() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::create_dir_all(r.join("a/sub")).unwrap();
        std::fs::create_dir_all(r.join("target")).unwrap();
        std::fs::write(r.join("a/x.txt"), b"x").unwrap();
        std::fs::write(r.join("a/sub/y.bin"), b"y").unwrap();
        std::fs::write(r.join("a/skip.tmp"), b"t").unwrap();
        std::fs::write(r.join("target/z"), b"z").unwrap();
        let items = map_dir(r, &MapOptions::ignoring(["target/", "*.tmp"])).unwrap();
        let rels: Vec<_> = items.iter().map(|i| i.rel.as_str()).collect();
        assert_eq!(rels, ["a", "a/sub", "a/sub/y.bin", "a/x.txt"]);
    }
}
