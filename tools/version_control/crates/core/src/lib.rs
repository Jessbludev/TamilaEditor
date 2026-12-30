//! Núcleo del VCS de Tamila (assets, objetos y estados; el código sigue en Git).
//!
//! ```text
//! Chunk    bytes crudos, id = BLAKE3                       (CDC: 16/64/256 KiB)
//! Blob     lista ordenada de chunks + tamaño               (un archivo)
//! Manifest path → (blob, tamaño, modo)                     (el árbol de trabajo)
//! Commit   manifest + padres + autor + ts + mensaje + code_ref (hash del commit de Git, opcional)
//! Ref      nombre → commit
//! ```
//! Todos los objetos se direccionan por el BLAKE3 de su contenido **lógico**; la compresión es asunto del
//! adapter de almacenamiento. Este crate no toca disco: define el modelo, los *ports* ([`ports`]) y las
//! operaciones ([`ops`]) sobre ellos, y trae adapters en memoria ([`testing`]) para probar sin IO.
pub mod model;
pub mod ops;
pub mod ports;
pub mod testing;

pub use model::{Blob, ChunkEntry, Commit, FileEntry, Manifest};
pub use ops::{diff, fsck, history, ingest, is_ancestor, load_blob, load_commit, load_manifest, merge_base, put_commit, put_manifest, read_blob, reachable, Change, FsckReport};
pub use ports::{validate_ref_name, ObjectStore, RefStore, StateLog, StateStore, StoreError};
pub use tamila_b3::Hash;

#[derive(Debug, thiserror::Error)]
pub enum VcsError {
    #[error("almacenamiento: {0}")]
    Store(#[from] StoreError),
    #[error("objeto malformado: {0}")]
    Malformed(String),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("integridad: {0}")]
    Integrity(String),
    #[error("nombre de ref inválido: {0:?}")]
    BadRefName(String),
}
pub type Result<T> = std::result::Result<T, VcsError>;
