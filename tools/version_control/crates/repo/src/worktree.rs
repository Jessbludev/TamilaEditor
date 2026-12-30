use crate::{ignore::IgnoreSet, RepoError, Result};
use std::{fs, path::{Path, PathBuf}};

pub(crate) struct ScanEntry {
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub mtime_ns: u128,
    pub mode: u32,
}

pub(crate) fn norm_mode(md: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if md.permissions().mode() & 0o111 != 0 { return 0o755; }
    }
    let _ = md;
    0o644
}

pub(crate) fn mtime_ns(md: &fs::Metadata) -> u128 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

/// Lista los archivos regulares bajo `root` (ordenados por ruta). Los symlinks se omiten y se cuentan:
/// el VCS no los versiona, y así un enlace no puede sacar el escaneo del proyecto.
pub(crate) fn scan(root: &Path, ignore: &IgnoreSet) -> Result<(Vec<ScanEntry>, u64)> {
    let (mut out, mut links) = (Vec::new(), 0u64);
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        for ent in fs::read_dir(&dir)? {
            let ent = ent?;
            let ft = ent.file_type()?;
            let name = ent.file_name().into_string().map_err(|n| RepoError::InvalidArgument(format!("nombre no UTF-8: {n:?}")))?;
            if ft.is_symlink() { links += 1; continue; }
            if ignore.is_ignored(&name, ft.is_dir()) { continue; }
            let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
            if ft.is_dir() { stack.push((ent.path(), rel)); continue; }
            if !ft.is_file() { continue; }
            tamila_format::validate_path(&rel).map_err(|e| RepoError::InvalidArgument(e.to_string()))?;
            let md = ent.metadata()?;
            out.push(ScanEntry { rel, abs: ent.path(), size: md.len(), mtime_ns: mtime_ns(&md), mode: norm_mode(&md) });
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok((out, links))
}
