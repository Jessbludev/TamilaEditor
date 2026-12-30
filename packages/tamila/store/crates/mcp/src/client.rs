use crate::{types::*, McpError, Result};
use serde_json::{json, Value};
use std::time::Duration;
use tamila_manifest::{Manifest, McpTransport};
use tamila_rpc::{transports, Peer, PeerBuilder, Transport};
use tokio::process::Child;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    pub content: Vec<Content>,
    pub is_error: bool,
}
impl ToolOutput {
    /// Concatenación de todos los bloques de texto.
    pub fn text(&self) -> String { self.content.iter().filter_map(|c| c.text.as_deref()).collect::<Vec<_>>().join("\n") }
}

pub struct McpClient {
    peer: Peer,
    pub server: Implementation,
    pub protocol_version: String,
    pub capabilities: Value,
    pub instructions: Option<String>,
}

fn field<T: serde::de::DeserializeOwned>(v: &Value, key: &str) -> Result<T> {
    serde_json::from_value(v.get(key).cloned().unwrap_or(Value::Null)).map_err(|e| McpError::BadResponse(format!("`{key}`: {e}")))
}

const MAX_PAGES: usize = 100;

impl McpClient {
    /// `initialize` + `notifications/initialized`.
    pub async fn connect(transport: Transport, client_name: &str, client_version: &str) -> Result<Self> { Self::connect_with(transport, client_name, client_version, LATEST_VERSION).await }

    pub async fn connect_with(transport: Transport, client_name: &str, client_version: &str, protocol_version: &str) -> Result<Self> {
        let peer = PeerBuilder::new().request_timeout(Duration::from_secs(30)).spawn(transport);
        let r = peer.call("initialize", json!({"protocolVersion": protocol_version, "capabilities": {}, "clientInfo": {"name": client_name, "version": client_version}})).await?;
        let version: String = field(&r, "protocolVersion")?;
        if !SUPPORTED_VERSIONS.contains(&version.as_str()) { return Err(McpError::UnsupportedVersion(version)); }
        let server = field(&r, "serverInfo")?;
        peer.notify("notifications/initialized", Value::Null).await?;
        Ok(Self { peer, server, protocol_version: version, capabilities: r.get("capabilities").cloned().unwrap_or(json!({})), instructions: r.get("instructions").and_then(Value::as_str).map(str::to_string) })
    }

    /// Conecta al servidor MCP descrito en un manifiesto, **solo si sus capacidades lo permiten**:
    /// stdio exige `spawn = true`; ws exige que el host figure en `net_hosts`. Para stdio devuelve
    /// también el proceso hijo (se mata al soltarlo).
    pub async fn connect_manifest(m: &Manifest, client_name: &str, client_version: &str) -> Result<(Self, Option<Child>)> {
        let spec = m.mcp.as_ref().ok_or_else(|| McpError::Denied("el manifiesto no declara [mcp]".into()))?;
        match &spec.transport {
            McpTransport::Stdio { command, args } => {
                if !m.capabilities.spawn { return Err(McpError::Denied(format!("{} no declara `spawn = true`", m.id))); }
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let (t, child) = transports::spawn_child(command, &args)?;
                Ok((Self::connect(t, client_name, client_version).await?, Some(child)))
            }
            McpTransport::Ws { url } => {
                let u = tamila_ws::utils::parse_ws_url(url)?;
                if !m.capabilities.allows_net(&u.host) { return Err(McpError::Denied(format!("host {} fuera de `net_hosts`", u.host))); }
                let sock = tamila_ws::WsClient::connect(url, &[]).await?;
                Ok((Self::connect(transports::from_ws(sock), client_name, client_version).await?, None))
            }
        }
    }

    pub fn peer(&self) -> &Peer { &self.peer }
    pub async fn ping(&self) -> Result<()> { self.peer.call("ping", Value::Null).await?; Ok(()) }

    async fn paged<T: serde::de::DeserializeOwned>(&self, method: &str, key: &str) -> Result<Vec<T>> {
        let (mut out, mut cursor) = (Vec::new(), None::<String>);
        for _ in 0..MAX_PAGES {
            let r = self.peer.call(method, cursor.as_ref().map_or(Value::Null, |c| json!({"cursor": c}))).await?;
            out.extend(field::<Vec<T>>(&r, key)?);
            match r.get("nextCursor").and_then(Value::as_str) { Some(c) => cursor = Some(c.to_string()), None => return Ok(out) }
        }
        Err(McpError::BadResponse("demasiadas páginas".into()))
    }

    pub async fn list_tools(&self) -> Result<Vec<ToolDef>> { self.paged("tools/list", "tools").await }
    pub async fn list_resources(&self) -> Result<Vec<ResourceDef>> { self.paged("resources/list", "resources").await }

    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolOutput> {
        let r = self.peer.call("tools/call", json!({"name": name, "arguments": arguments})).await?;
        Ok(ToolOutput { content: field(&r, "content")?, is_error: r.get("isError").and_then(Value::as_bool).unwrap_or(false) })
    }

    /// Texto del recurso (concatena los bloques `text`).
    pub async fn read_resource(&self, uri: &str) -> Result<String> {
        let r = self.peer.call("resources/read", json!({"uri": uri})).await?;
        let contents: Vec<Value> = field(&r, "contents")?;
        Ok(contents.iter().filter_map(|c| c.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"))
    }
}
