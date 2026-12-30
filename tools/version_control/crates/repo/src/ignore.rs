use std::{collections::HashSet, fs, path::Path};

/// Patrones: `nombre` (cualquier componente), `*.ext` (archivos), `dir/` (solo directorios).
/// `.avcs` y `.git` se excluyen siempre.
#[derive(Debug, Default, Clone)]
pub(crate) struct IgnoreSet {
    names: HashSet<String>,
    exts: Vec<String>,
    dirs: HashSet<String>,
}

impl IgnoreSet {
    pub fn load(root: &Path) -> Self {
        let mut s = Self::default();
        s.dirs.insert(".avcs".into());
        s.dirs.insert(".git".into());
        if let Ok(text) = fs::read_to_string(root.join(".avcsignore")) {
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
                if let Some(d) = line.strip_suffix('/') { s.dirs.insert(d.to_string()); }
                else if let Some(e) = line.strip_prefix("*.") { s.exts.push(format!(".{e}")); }
                else { s.names.insert(line.to_string()); }
            }
        }
        s
    }
    pub fn is_ignored(&self, name: &str, is_dir: bool) -> bool {
        if is_dir { return self.dirs.contains(name) || self.names.contains(name); }
        self.names.contains(name) || self.exts.iter().any(|e| name.len() > e.len() && name.ends_with(e.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(".avcsignore"), "# comentario\n*.tmp\ncache/\nthumbs.db\n\n").unwrap();
        let s = IgnoreSet::load(d.path());
        assert!(s.is_ignored(".avcs", true) && s.is_ignored(".git", true));
        assert!(s.is_ignored("a.tmp", false) && !s.is_ignored(".tmp", false) && !s.is_ignored("a.tmpx", false));
        assert!(s.is_ignored("cache", true) && !s.is_ignored("cache", false), "`dir/` solo aplica a directorios");
        assert!(s.is_ignored("thumbs.db", false) && s.is_ignored("thumbs.db", true));
        assert!(!s.is_ignored("a.png", false));
    }
}
