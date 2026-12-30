//! Detección de contenedores malformados / hostiles antes de usarlos.
use crate::{EntryKind, Index, HEADER_LEN};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FormatError {
    #[error("magic inválido")]
    BadMagic,
    #[error("versión no soportada: {0}")]
    UnsupportedVersion(u16),
    #[error("datos truncados")]
    Truncated,
    #[error("bytes sobrantes tras el índice")]
    TrailingBytes,
    #[error("codec desconocido: {0}")]
    UnknownCodec(u8),
    #[error("tipo de entrada desconocido: {0}")]
    UnknownKind(u8),
    #[error("UTF-8 inválido")]
    Utf8,
    #[error("excede el límite: {0}")]
    TooLarge(&'static str),
    #[error("ruta inválida {0:?}: {1}")]
    BadPath(String, &'static str),
    #[error("entradas no ordenadas o duplicadas en {0:?}")]
    NotSorted(String),
    #[error("chunk fuera de la región de datos en {path:?} (offset {offset}, len {len})")]
    ChunkOutOfBounds { path: String, offset: u64, len: u64 },
    #[error("tamaño inconsistente en {path:?}: declarado {declared}, suma de chunks {actual}")]
    SizeMismatch { path: String, declared: u64, actual: u64 },
    #[error("el directorio {0:?} no puede tener chunks")]
    DirWithData(String),
}

/// Límites defensivos (anti decompression-bomb / DoS).
#[derive(Debug, Clone)]
pub struct Limits {
    pub max_entries: usize,
    pub max_path_len: usize,
    pub max_chunks_per_entry: usize,
    pub max_chunk_raw: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self { max_entries: 4_000_000, max_path_len: 4096, max_chunks_per_entry: 8_000_000, max_chunk_raw: 64 * 1024 * 1024 }
    }
}

/// Una ruta válida es relativa, con `/`, sin `.`/`..`, sin vacíos, sin NUL ni `\`.
pub fn validate_path(p: &str) -> Result<(), FormatError> {
    let bad = |why| Err(FormatError::BadPath(p.to_string(), why));
    if p.is_empty() { return bad("vacía"); }
    if p.starts_with('/') { return bad("absoluta"); }
    if p.contains('\0') { return bad("contiene NUL"); }
    if p.contains('\\') { return bad("contiene '\\'"); }
    for comp in p.split('/') {
        match comp {
            "" => return bad("componente vacío"),
            "." | ".." => return bad("componente '.' o '..'"),
            _ => {}
        }
    }
    // Rechazar letras de unidad tipo "C:" (extracción en Windows)
    if p.split('/').next().is_some_and(|c| c.len() == 2 && c.ends_with(':')) { return bad("unidad de disco"); }
    Ok(())
}

/// `data_end`: offset donde termina la región de datos (= `index_offset`).
pub fn validate_index(idx: &Index, data_end: u64, limits: &Limits) -> Result<(), FormatError> {
    let mut prev: Option<&str> = None;
    for e in &idx.entries {
        validate_path(&e.path)?;
        if e.path.len() > limits.max_path_len { return Err(FormatError::TooLarge("path")); }
        if let Some(p) = prev {
            if p >= e.path.as_str() { return Err(FormatError::NotSorted(e.path.clone())); }
        }
        prev = Some(&e.path);
        if e.kind == EntryKind::Dir && !e.chunks.is_empty() { return Err(FormatError::DirWithData(e.path.clone())); }
        let mut total: u64 = 0;
        for c in &e.chunks {
            if c.raw_len > limits.max_chunk_raw { return Err(FormatError::TooLarge("chunk")); }
            let end = c.offset.checked_add(c.stored_len as u64);
            let ok = c.offset >= HEADER_LEN && end.is_some_and(|x| x <= data_end);
            if !ok {
                return Err(FormatError::ChunkOutOfBounds { path: e.path.clone(), offset: c.offset, len: c.stored_len as u64 });
            }
            total = total.saturating_add(c.raw_len as u64);
        }
        if e.kind == EntryKind::File && total != e.size {
            return Err(FormatError::SizeMismatch { path: e.path.clone(), declared: e.size, actual: total });
        }
    }
    Ok(())
}
