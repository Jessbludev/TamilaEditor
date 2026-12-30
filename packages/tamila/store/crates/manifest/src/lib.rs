//! Manifiesto (`manifest.toml`) de un paquete del store y su release firmado.
//!
//! ```toml
//! id = "acme.terrain-tools"
//! name = "Terrain Tools"
//! version = "1.2.0"
//! kind = "plugin"            # plugin | mcp | tool
//! entry = "plugin.wasm"
//! editor_req = ">=0.1, <0.3"
//! [dependencies]
//! "acme.noise" = "^2.0"
//! [capabilities]
//! fs_read = ["assets"]
//! editor_api = ["scene.query"]
//! ```
mod release;
mod schema;

pub use release::{SignedRelease, RELEASE_CONTEXT};
pub use schema::{Capabilities, Kind, Manifest, McpSpec, McpTransport};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ManifestError {
    #[error("TOML inválido: {0}")]
    Toml(String),
    #[error("campo inválido `{field}`: {why}")]
    Invalid { field: &'static str, why: String },
    #[error("release firmado malformado: {0}")]
    BadRelease(&'static str),
    #[error("firma: {0}")]
    Signature(#[from] tamila_sign::SignError),
    #[error("firmante no confiable: {0}")]
    UntrustedSigner(String),
    #[error("hash: {0}")]
    Hash(#[from] tamila_b3::HashParseError),
}
pub type Result<T> = std::result::Result<T, ManifestError>;

pub(crate) fn invalid<T>(field: &'static str, why: impl Into<String>) -> Result<T> {
    Err(ManifestError::Invalid { field, why: why.into() })
}
