//! Capa de wire de la red de Tamila.
//!
//! - [`buffers`]: `BufWriter`/`BufReader` (LE, varints, límites).
//! - [`contract`]: trait `Contract` (mensaje tipado), `Envelope` con CRC32 y `Registry` de esquemas.
//! - [`version`]: `Version`, `VersionRange` y negociación.
pub mod buffers;
pub mod contract;
pub mod utils;
pub mod version;

pub use buffers::{BufReader, BufWriter};
pub use contract::{Contract, Envelope, Registry, FLAG_ERROR, FLAG_REQUEST, FLAG_RESPONSE};
pub use version::{negotiate, Version, VersionRange};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("datos truncados")]
    Truncated,
    #[error("varint inválido o desbordado")]
    Varint,
    #[error("campo demasiado grande ({0} > {1})")]
    TooLarge(usize, usize),
    #[error("UTF-8 inválido")]
    Utf8,
    #[error("tag desconocido: {0}")]
    BadTag(u8),
    #[error("CRC no coincide")]
    Crc,
    #[error("mensaje inesperado: esperado {expected:#x}, recibido {got:#x}")]
    UnexpectedMessage { expected: u32, got: u32 },
    #[error("bytes sobrantes tras decodificar ({0})")]
    TrailingBytes(usize),
    #[error("versión inválida: {0}")]
    BadVersion(String),
}
pub type Result<T> = std::result::Result<T, ProtoError>;
