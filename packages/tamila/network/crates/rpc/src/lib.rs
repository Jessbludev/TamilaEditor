//! JSON-RPC 2.0 punto a punto: ambos extremos pueden llamar y atender métodos.
//!
//! - [`jsonrpc`]: tipos y (de)serialización según la especificación (sin batch).
//! - [`peer`]: `Peer` / `PeerBuilder` (correlación de ids, timeouts, concurrencia acotada).
//! - [`transports`]: puentes hacia canales de mensajes (`Transport`).
pub mod jsonrpc;
pub mod peer;
pub mod transports;

pub use jsonrpc::{Id, Incoming, RpcError};
pub use peer::{Peer, PeerBuilder, Transport};
