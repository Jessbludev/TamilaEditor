use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LATEST_VERSION: &str = "2025-06-18";
pub const SUPPORTED_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Código de error MCP para recursos inexistentes.
pub const RESOURCE_NOT_FOUND: i64 = -32002;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDef {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub input_schema: Value,
}
impl ToolDef {
    pub fn new(name: &str, description: &str, input_schema: Value) -> Self { Self { name: name.into(), description: description.into(), input_schema } }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDef {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub mime_type: String,
}

/// Bloque de contenido; los servidores ajenos pueden devolver tipos que no sean `text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Content {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}
impl Content {
    pub fn text(t: impl Into<String>) -> Self { Self { kind: "text".into(), text: Some(t.into()) } }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Implementation { pub name: String, pub version: String }
