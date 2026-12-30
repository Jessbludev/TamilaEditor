use std::{fs, path::{Path, PathBuf}};

fn is_oid(s: &str) -> bool { matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()) }

fn git_dir(root: &Path) -> Option<PathBuf> {
    let dot = root.join(".git");
    if dot.is_dir() { return Some(dot); }
    // worktrees/submódulos: `.git` es un archivo "gitdir: <ruta>"
    let t = fs::read_to_string(&dot).ok()?;
    let p = Path::new(t.trim().strip_prefix("gitdir:")?.trim());
    Some(if p.is_absolute() { p.to_path_buf() } else { root.join(p) })
}

/// Hash del commit de Git actual del proyecto (sin invocar `git`): sigue `HEAD` → ref suelta → `packed-refs`.
pub fn detect_git_head(root: &Path) -> Option<String> {
    let g = git_dir(root)?;
    let head = fs::read_to_string(g.join("HEAD")).ok()?;
    let head = head.trim();
    let Some(r) = head.strip_prefix("ref:").map(str::trim) else { return is_oid(head).then(|| head.to_string()) };
    if r.contains("..") || r.starts_with('/') { return None; }
    if let Ok(s) = fs::read_to_string(g.join(r)) { let s = s.trim(); if is_oid(s) { return Some(s.to_string()); } }
    let packed = fs::read_to_string(g.join("packed-refs")).ok()?;
    packed.lines().filter(|l| !l.starts_with('#') && !l.starts_with('^')).find_map(|l| {
        let (oid, name) = l.split_once(' ')?;
        (name == r && is_oid(oid)).then(|| oid.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "0123456789abcdef0123456789abcdef01234567";
    const B: &str = "fedcba9876543210fedcba9876543210fedcba98";

    #[test]
    fn loose_packed_detached_and_missing() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(detect_git_head(d.path()), None);
        let g = d.path().join(".git");
        fs::create_dir_all(g.join("refs/heads")).unwrap();
        fs::write(g.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(detect_git_head(d.path()), None, "rama sin commits");
        fs::write(g.join("packed-refs"), format!("# pack-refs\n{B} refs/heads/main\n^{A}\n")).unwrap();
        assert_eq!(detect_git_head(d.path()).as_deref(), Some(B), "packed-refs");
        fs::write(g.join("refs/heads/main"), format!("{A}\n")).unwrap();
        assert_eq!(detect_git_head(d.path()).as_deref(), Some(A), "la ref suelta gana");
        fs::write(g.join("HEAD"), format!("{B}\n")).unwrap();
        assert_eq!(detect_git_head(d.path()).as_deref(), Some(B), "detached");
        fs::write(g.join("HEAD"), "ref: refs/heads/../../x\n").unwrap();
        assert_eq!(detect_git_head(d.path()), None, "ruta sospechosa");
        fs::write(g.join("HEAD"), "basura").unwrap();
        assert_eq!(detect_git_head(d.path()), None);
    }
}
