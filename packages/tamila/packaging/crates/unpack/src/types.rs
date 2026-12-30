use tamila_b3::Hash;
use tamila_format::FormatError;

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("formato: {0}")]
    Format(#[from] FormatError),
    #[error("compresión: {0}")]
    Compressor(#[from] tamila_compressor::Error),
    #[error("no existe: {0:?}")]
    NotFound(String),
    #[error("{0:?} no es un archivo")]
    NotAFile(String),
    #[error("integridad: {0}")]
    Integrity(String),
    #[error("ruta insegura: {0:?}")]
    UnsafePath(String),
    #[error("ya existe: {0:?}")]
    Exists(String),
}
pub type Result<T> = std::result::Result<T, UnpackError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackInfo {
    pub version: u16,
    pub files: u64,
    pub dirs: u64,
    pub raw_bytes: u64,
    pub pack_bytes: u64,
    pub index_hash: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub what: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerifyReport {
    pub files_checked: u64,
    pub chunks_checked: u64,
    pub bytes_checked: u64,
    pub problems: Vec<Problem>,
}
impl VerifyReport {
    pub fn is_ok(&self) -> bool { self.problems.is_empty() }
}
