//! WebSocket sobre tokio-tungstenite (solo `ws://`; TLS se termina en un proxy o se añade por feature).
pub mod pools;
pub mod sockets;
pub mod utils;

pub use pools::{PoolEvent, SocketId, SocketPool};
pub use sockets::{WsClient, WsMessage, WsSender, WsServer, WsSocket};

#[derive(Debug, thiserror::Error)]
pub enum WsError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("websocket: {0}")]
    Ws(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("URL inválida: {0}")]
    BadUrl(String),
    #[error("handshake WebSocket: tiempo agotado")]
    HandshakeTimeout,
    #[error("socket cerrado")]
    Closed,
    #[error("cola de envío llena")]
    Full,
    #[error("origen no permitido: {0}")]
    Origin(String),
    #[error("pool lleno (máx {0})")]
    PoolFull(usize),
    #[error("socket desconocido: {0}")]
    UnknownSocket(u64),
}
pub type Result<T> = std::result::Result<T, WsError>;
