//! Compresión y empaquetado de directorios en `.tpk`.
//!
//! - [`chucking`]: partición en chunks (tamaño fijo o content-defined).
//! - [`compression`]: codecs (store/zstd) y política `Auto`.
//! - [`mapper`] + [`metadata`]: recorrido determinista de directorios.
//! - [`index`]: construcción del índice (orden, directorios implícitos).
//! - [`realtime`]: [`PackWriter`], escritura incremental sin `Seek`.
//! - [`patches`]: parches delta a nivel de chunk entre dos versiones de un pack.
pub mod chucking;
pub mod compression;
pub mod index;
pub mod mapper;
pub mod metadata;
pub mod patches;
pub mod realtime;

use std::{fs::File, io::{self, BufWriter, Write}, path::Path};

pub use chucking::{ChunkReader, Chunker};
pub use compression::CodecPolicy;
pub use mapper::MapOptions;
pub use metadata::FileMeta;
pub use patches::{apply_patch, create_patch, ChunkSource, PatchStats, StoredChunk};
pub use realtime::{PackOptions, PackWriter, Progress, Stats};
use tamila_b3::Hash;
use tamila_format::FormatError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("E/S: {0}")]
    Io(#[from] io::Error),
    #[error("formato: {0}")]
    Format(#[from] FormatError),
    #[error("compresión: {0}")]
    Compression(String),
    #[error("integridad: {0}")]
    Integrity(String),
    #[error("chunk ausente: {0}")]
    MissingChunk(Hash),
    #[error("ruta duplicada: {0:?}")]
    Duplicate(String),
    #[error("conflicto archivo/directorio en {0:?}")]
    PathConflict(String),
    #[error("parche inválido: {0}")]
    BadPatch(&'static str),
    #[error("opciones inválidas: {0}")]
    Options(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;

/// Empaqueta `root` en `out` (streaming). Determinista si `opts.reproducible`.
pub fn pack_dir<W: Write>(root: &Path, out: W, opts: PackOptions, map: &MapOptions) -> Result<(W, Stats)> {
    let mut w = PackWriter::new(out, opts)?;
    for item in mapper::map_dir(root, map)? {
        let md = std::fs::metadata(&item.abs)?;
        let meta = FileMeta::from_fs(&md, w.options().reproducible);
        match item.kind {
            tamila_format::EntryKind::Dir => w.add_dir(&item.rel, meta)?,
            tamila_format::EntryKind::File => w.add_file(&item.rel, meta, File::open(&item.abs)?)?,
        }
    }
    w.finish()
}

pub fn pack_dir_to_file(root: &Path, dest: &Path, opts: PackOptions, map: &MapOptions) -> Result<Stats> {
    let f = BufWriter::new(File::create(dest)?);
    let (mut f, stats) = pack_dir(root, f, opts, map)?;
    f.flush()?;
    f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(stats)
}
