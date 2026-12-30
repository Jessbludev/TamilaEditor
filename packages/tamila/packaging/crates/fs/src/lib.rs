//! VFS del editor.
//!
//! - [`location`]: `VPath`, rutas virtuales normalizadas.
//! - [`fs`]: trait `FileSystem` y backends `OsFs` / `MemFs`.
//! - [`vfs`]: montajes superpuestos (overlay) con directorios sintéticos.
//! - [`loader`]: `PackFs` (packs `.tpk`) y `Loader` con caché de assets.
//! - [`indexing`]: índice por extensión/nombre/glob.
pub mod fs;
pub mod indexing;
pub mod loader;
pub mod location;
pub mod vfs;

pub use fs::{DirEntry, FileSystem, FsError, MemFs, Metadata, NodeKind, OsFs};
pub use indexing::TreeIndex;
pub use loader::{AssetKind, Loader, PackFs};
pub use location::VPath;
pub use vfs::{MountId, Vfs};
