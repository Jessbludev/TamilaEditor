//! Conexiones de bajo nivel.
//!
//! - [`tcp`]: frames `u32 BE + bytes` sobre cualquier `AsyncRead + AsyncWrite` (TCP real o `duplex` en tests).
//! - [`udp`]: datagramas con cabecera, número de secuencia y filtro anti-replay.
//! - [`control_plane`]: handshake con negociación de versión + digest de esquemas, y keepalive.
pub mod control_plane;
pub mod tcp;
pub mod udp;

pub use control_plane::{client_handshake, server_handshake, ControlMessage, Keepalive, Session, PROTOCOL_RANGE};
pub use tcp::{connect, Framed, FramedTcp, TcpServer, MAX_FRAME};
pub use udp::{Datagram, ReplayWindow, UdpChannel, MAX_PAYLOAD};

#[derive(Debug, thiserror::Error)]
pub enum ConnError {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocolo: {0}")]
    Proto(#[from] tamila_proto::ProtoError),
    #[error("frame demasiado grande: {0} > {1}")]
    FrameTooLarge(usize, usize),
    #[error("conexión cerrada")]
    Closed,
    #[error("tiempo de espera agotado")]
    Timeout,
    #[error("handshake fallido: {0}")]
    Handshake(String),
    #[error("rechazado por el peer: {0}")]
    Rejected(String),
    #[error("datagrama demasiado grande: {0} > {1}")]
    DatagramTooLarge(usize, usize),
    #[error("sin peer configurado")]
    NoPeer,
}
pub type Result<T> = std::result::Result<T, ConnError>;
