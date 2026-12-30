use std::fs;

/// Metadatos que se guardan en el índice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileMeta {
    pub mode: u32,
    pub mtime: u64,
}

impl FileMeta {
    pub const FILE: FileMeta = FileMeta { mode: 0o644, mtime: 0 };
    pub const EXEC: FileMeta = FileMeta { mode: 0o755, mtime: 0 };
    pub const DIR: FileMeta = FileMeta { mode: 0o755, mtime: 0 };

    /// Con `reproducible`, el modo se normaliza a 0644/0755 y `mtime` a 0
    /// (mismo contenido ⇒ mismo pack, byte a byte).
    pub fn from_fs(md: &fs::Metadata, reproducible: bool) -> Self {
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            md.permissions().mode() & 0o7777
        };
        #[cfg(not(unix))]
        let mode = if md.is_dir() { 0o755 } else { 0o644 };
        if reproducible {
            let exec = md.is_dir() || mode & 0o111 != 0;
            return if exec { Self::EXEC } else { Self::FILE };
        }
        let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        FileMeta { mode, mtime }
    }
}
