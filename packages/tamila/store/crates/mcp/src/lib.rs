//! MCP (Model Context Protocol) sobre `tamila-rpc`.
//!
//! Alcance: `initialize` (con negociación de versión), `ping`, `tools/list`, `tools/call`,
//! `resources/list`, `resources/read`. Contenido de tipo texto. Sin sampling, prompts ni suscripciones.
//!
//! Seguridad: el servidor valida los argumentos de cada tool contra su `inputSchema` (subconjunto de
//! JSON Schema: `required`, `properties.*.type`, `additionalProperties: false`) antes de ejecutarla, y el
//! cliente solo se conecta a un servidor descrito en un manifiesto si `capabilities` lo permite
//! (`spawn` para stdio, `net_hosts` para ws).
mod client;
mod schema;
mod server;
mod types;

pub use client::{McpClient, ToolOutput};
pub use schema::validate_args;
pub use server::McpServer;
pub use types::*;

#[derive(Debug, thiserror::Error)]
pub enum McpError {
    #[error("rpc: {0}")]
    Rpc(#[from] tamila_rpc::RpcError),
    #[error("versión de protocolo no soportada por el servidor: {0}")]
    UnsupportedVersion(String),
    #[error("respuesta inválida: {0}")]
    BadResponse(String),
    #[error("conexión denegada por las capacidades del manifiesto: {0}")]
    Denied(String),
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),
    #[error("websocket: {0}")]
    Ws(#[from] tamila_ws::WsError),
}
pub type Result<T> = std::result::Result<T, McpError>;
