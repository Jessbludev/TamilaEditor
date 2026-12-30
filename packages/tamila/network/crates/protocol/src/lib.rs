//! Protocolo de aplicación del editor sobre `tamila-proto`.
//!
//! - [`types`]: estructuras de los mensajes.
//! - [`groups`]: grupos y rangos de ids (`id = grupo << 8 | índice`), registro y digest de esquemas.
//! - [`implementation`]: `impl Contract`, la unión `Message` y el `Dispatcher`.
//!
//! El grupo `0x00` queda reservado al plano de control (`tamila-connection`).
pub mod groups;
pub mod implementation;
pub mod types;

pub use groups::{registry, schema_digest, Group};
pub use implementation::{Dispatcher, Message};
pub use types::*;

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("wire: {0}")]
    Proto(#[from] tamila_proto::ProtoError),
    #[error("mensaje desconocido: {0:#06x}")]
    UnknownMessage(u32),
}
pub type Result<T> = std::result::Result<T, ProtocolError>;
