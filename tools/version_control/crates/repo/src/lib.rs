//! Repositorio local del VCS de Tamila (assets, objetos y estados; el código sigue en Git).
//!
//! ```text
//! <proyecto>/
//!   .avcs/            objects/ refs/{heads,tags,autosave}/ tmp/ HEAD statcache config lock
//!   .avcsignore       patrones: nombre, *.ext, dir/
//! ```
//! - [`Repo`]: `init/open`, `status`, `commit`, `autosave`, `checkout`, ramas y tags, `gc`, `fsck`.
//! - [`RepoFs`]: vista de solo lectura de cualquier commit como `tamila_fs::FileSystem` (historia
//!   "virtualizada" montable en el VFS; el working tree sigue siendo real para herramientas externas).
//! - [`VersionControlTool`]: el repo como `Tool` del editor (comandos/eventos tipados).
//!
//! Alcance actual: un único usuario local. Sin locks por path ni merge (se añadirán tras la sincronización
//! entre equipos, detrás de los mismos ports).
mod git;
mod ignore;
mod lock;
mod repo;
mod repofs;
mod statcache;
mod tool;
mod worktree;

pub use git::detect_git_head;
pub use repo::{BranchInfo, CheckoutStats, CodeRef, CommitOptions, Head, Repo, RepoEvent, SnapshotStats};
pub use repofs::RepoFs;
pub use tool::VersionControlTool;
pub use tamila_vcs_core::{Change, Commit, FsckReport, Hash, Manifest};

#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    #[error("{0}")]
    Vcs(#[from] tamila_vcs_core::VcsError),
    #[error("almacenamiento: {0}")]
    Store(#[from] tamila_vcs_core::StoreError),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0} no es un repositorio (falta .avcs)")]
    NotARepo(String),
    #[error("ya existe un repositorio en {0}")]
    AlreadyInitialized(String),
    #[error("nada que confirmar: el árbol de trabajo coincide con el último commit")]
    NothingToCommit,
    #[error("hay cambios sin confirmar ({} archivos): {}", .0.len(), .0.iter().take(5).cloned().collect::<Vec<_>>().join(", "))]
    Dirty(Vec<String>),
    #[error("revisión desconocida: {0}")]
    UnknownRevision(String),
    #[error("la rama `{0}` ya existe")]
    BranchExists(String),
    #[error("la rama `{0}` no existe")]
    BranchNotFound(String),
    #[error("no se puede borrar la rama actual `{0}`")]
    CurrentBranch(String),
    #[error("el tag `{0}` ya existe (los tags son inmutables)")]
    TagExists(String),
    #[error("la rama todavía no tiene commits")]
    Unborn,
    #[error("otro proceso (pid {0}) está modificando el repositorio")]
    Locked(u32),
    #[error("la ref `{0}` cambió mientras se operaba; reintenta")]
    RefMoved(String),
    #[error("ruta insegura o conflicto en el árbol de trabajo: {0}")]
    UnsafePath(String),
    #[error("argumento inválido: {0}")]
    InvalidArgument(String),
}
pub type Result<T> = std::result::Result<T, RepoError>;
