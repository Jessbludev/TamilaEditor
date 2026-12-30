use crate::{Hash, Result, VcsError};
use std::io;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("objeto no encontrado: {0}")]
    NotFound(Hash),
    #[error("objeto corrupto: {0}")]
    Corrupt(Hash),
    #[error("E/S: {0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Other(String),
}

/// Almacén direccionado por contenido. `put` devuelve el BLAKE3 de `data` (clave lógica); la forma en que
/// se guarda (raw/LZ4/Zstd, loose/pack, local/remoto) es asunto del adapter. `get` DEBE verificar el hash.
pub trait ObjectStore: Send + Sync {
    fn put(&self, data: &[u8]) -> std::result::Result<Hash, StoreError>;
    fn get(&self, h: &Hash) -> std::result::Result<Vec<u8>, StoreError>;
    fn contains(&self, h: &Hash) -> std::result::Result<bool, StoreError>;
}

/// Nombres de ref: segmentos `[A-Za-z0-9._-]`, separados por `/`, sin `..`, sin segmentos vacíos ni que
/// empiecen por `.`, sin sufijo `.lock`, máx. 200 caracteres.
pub fn validate_ref_name(n: &str) -> Result<()> {
    let ok = !n.is_empty()
        && n.len() <= 200
        && !n.ends_with(".lock")
        && n.split('/').all(|s| !s.is_empty() && !s.starts_with('.') && !s.contains("..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')));
    if ok { Ok(()) } else { Err(VcsError::BadRefName(n.to_string())) }
}

/// Punteros nombrados. `compare_and_set` es atómico respecto a otros escritores del mismo store.
pub trait RefStore: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Hash>>;
    /// `expected`/`new` = `None` significa "no existe"/"borrar". Devuelve `false` si `expected` no coincidía.
    fn compare_and_set(&self, name: &str, expected: Option<Hash>, new: Option<Hash>) -> Result<bool>;
    /// Refs cuyo nombre empieza por `prefix`, ordenadas.
    fn list(&self, prefix: &str) -> Result<Vec<(String, Hash)>>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateLog {
    /// Último snapshot `(seq, bytes)`.
    pub snapshot: Option<(u64, Vec<u8>)>,
    /// Operaciones posteriores al snapshot, en orden.
    pub ops: Vec<(u64, Vec<u8>)>,
}

/// Estados pequeños y estructurados (escenas, objetos del engine): snapshot + op-log append-only
/// (modelo RDB+AOF). Port definido ya; la implementación llega con el engine.
pub trait StateStore: Send + Sync {
    fn append_op(&self, key: &str, op: &[u8]) -> Result<u64>;
    /// Escribe un snapshot que sustituye a todas las operaciones anteriores (compactación).
    fn save_snapshot(&self, key: &str, snapshot: &[u8]) -> Result<u64>;
    fn load(&self, key: &str) -> Result<Option<StateLog>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ref_names() {
        for ok in ["heads/main", "tags/v1.0", "autosave/heads/main", "a_b-c.d"] { assert!(validate_ref_name(ok).is_ok(), "{ok}"); }
        for bad in ["", "/a", "a/", "a//b", "../x", "a/../b", ".hidden", "a/.b", "x.lock", "a b", "a\\b", "é", &"x".repeat(201)] { assert!(validate_ref_name(bad).is_err(), "{bad:?}"); }
    }
}
