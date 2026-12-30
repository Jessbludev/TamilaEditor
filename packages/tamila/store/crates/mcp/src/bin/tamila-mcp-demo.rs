//! Servidor MCP de demostración por stdio (también usado en los tests de integración).
use serde_json::json;
use tamila_mcp::{McpServer, ResourceDef, ToolDef};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let peer = McpServer::new("tamila-demo", env!("CARGO_PKG_VERSION"))
        .instructions("Servidor de demostración del store de Tamila.")
        .tool(ToolDef::new("add", "Suma dos enteros", json!({"type":"object","required":["a","b"],"properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"additionalProperties":false})), |a| async move {
            Ok((a["a"].as_i64().unwrap_or(0) + a["b"].as_i64().unwrap_or(0)).to_string())
        })
        .resource(ResourceDef { uri: "demo://readme".into(), name: "README".into(), description: String::new(), mime_type: "text/plain".into() }, || async { Ok("hola desde el recurso".to_string()) })
        .serve(tamila_rpc::transports::stdio_self());
    peer.closed().await;
}
