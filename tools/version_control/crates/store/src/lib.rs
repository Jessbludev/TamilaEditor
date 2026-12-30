//! Adapters en disco para `tamila-vcs-core`.
//!
//! - [`DiskStore`]: objetos sueltos `objects/ab/cdef…` con framing `[T O ver codec][raw_len u64][payload]`.
//!   Ingest barato (LZ4 inline), assets ya comprimidos se guardan raw (magic bytes + muestreo), y
//!   `densify` recomprime a Zstd en segundo plano con presupuesto de tiempo/bytes.
//! - [`FileRefs`]: refs como archivos, con escritura atómica y `compare_and_set`.
//!
//! Orden de durabilidad: datos → `fsync` → `rename` → `fsync` del directorio. Nunca metadata antes que datos.
//! Pendiente (diseño aprobado, fase posterior): packs append-only con índice persistente, Bloom delante del
//! índice, diccionarios Zstd por clase y política de tiers con histéresis.
mod codec;
mod disk;
mod refs;

pub use codec::{choose_codec, Codec, Tier};
pub use disk::{DensifyOptions, DensifyStats, DiskStore, GcStats, StoreConfig, StoreStats};
pub use refs::FileRefs;
