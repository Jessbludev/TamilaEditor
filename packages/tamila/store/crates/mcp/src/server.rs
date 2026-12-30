use crate::{schema::validate_args, types::*};
use serde_json::{json, Value};
use std::{collections::BTreeMap, future::Future, pin::Pin, sync::{atomic::{AtomicBool, Ordering}, Arc}};
use tamila_rpc::{jsonrpc::INVALID_REQUEST, Peer, PeerBuilder, RpcError, Transport};

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type ToolFn = Arc<dyn Fn(Value) -> BoxFut<Result<String, String>> + Send + Sync>;
type ReadFn = Arc<dyn Fn() -> BoxFut<Result<String, String>> + Send + Sync>;

/// Servidor MCP. Cada tool devuelve `Ok(texto)` o `Err(mensaje)`; un `Err` se reporta al cliente
/// como resultado con `isError: true` (no como error de protocolo), como indica la especificación.
pub struct McpServer {
    name: String,
    version: String,
    instructions: Option<String>,
    tools: BTreeMap<String, (ToolDef, ToolFn)>,
    resources: BTreeMap<String, (ResourceDef, ReadFn)>,
}

impl McpServer {
    pub fn new(name: &str, version: &str) -> Self {
        Self { name: name.into(), version: version.into(), instructions: None, tools: BTreeMap::new(), resources: BTreeMap::new() }
    }
    pub fn instructions(mut self, text: &str) -> Self { self.instructions = Some(text.into()); self }

    pub fn tool<F, Fut>(mut self, def: ToolDef, f: F) -> Self
    where F: Fn(Value) -> Fut + Send + Sync + 'static, Fut: Future<Output = Result<String, String>> + Send + 'static {
        self.tools.insert(def.name.clone(), (def, Arc::new(move |a| Box::pin(f(a)))));
        self
    }
    pub fn resource<F, Fut>(mut self, def: ResourceDef, f: F) -> Self
    where F: Fn() -> Fut + Send + Sync + 'static, Fut: Future<Output = Result<String, String>> + Send + 'static {
        self.resources.insert(def.uri.clone(), (def, Arc::new(move || Box::pin(f()))));
        self
    }

    /// Atiende en `transport` hasta que se cierre.
    pub fn serve(self, transport: Transport) -> Peer {
        let this = Arc::new(self);
        let ready = Arc::new(AtomicBool::new(false));
        let guard = |ready: &Arc<AtomicBool>| if ready.load(Ordering::SeqCst) { Ok(()) } else { Err(RpcError::new(INVALID_REQUEST, "servidor no inicializado: falta `initialize`")) };

        let (s, r) = (this.clone(), ready.clone());
        let init = move |p: Value| { let (s, r) = (s.clone(), r.clone()); async move {
            let asked = p.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let version = if SUPPORTED_VERSIONS.contains(&asked) { asked } else { LATEST_VERSION };
            r.store(true, Ordering::SeqCst);
            let mut caps = json!({});
            if !s.tools.is_empty() { caps["tools"] = json!({"listChanged": false}); }
            if !s.resources.is_empty() { caps["resources"] = json!({"listChanged": false, "subscribe": false}); }
            let mut res = json!({"protocolVersion": version, "capabilities": caps, "serverInfo": {"name": s.name, "version": s.version}});
            if let Some(i) = &s.instructions { res["instructions"] = json!(i); }
            Ok(res)
        } };

        let (s, r) = (this.clone(), ready.clone());
        let tools_list = move |_p: Value| { let (s, r) = (s.clone(), r.clone()); async move {
            guard(&r)?;
            Ok(json!({"tools": s.tools.values().map(|(d, _)| d).collect::<Vec<_>>()}))
        } };

        let (s, r) = (this.clone(), ready.clone());
        let tools_call = move |p: Value| { let (s, r) = (s.clone(), r.clone()); async move {
            guard(&r)?;
            let name = p.get("name").and_then(Value::as_str).ok_or_else(|| RpcError::invalid_params("falta `name`"))?;
            let (def, f) = s.tools.get(name).ok_or_else(|| RpcError::invalid_params(format!("tool desconocida: {name}")))?;
            let args = p.get("arguments").cloned().unwrap_or(Value::Null);
            validate_args(&def.input_schema, &args).map_err(RpcError::invalid_params)?;
            let (text, is_error) = match f(args).await { Ok(t) => (t, false), Err(e) => (e, true) };
            Ok(json!({"content": [Content::text(text)], "isError": is_error}))
        } };

        let (s, r) = (this.clone(), ready.clone());
        let res_list = move |_p: Value| { let (s, r) = (s.clone(), r.clone()); async move {
            guard(&r)?;
            Ok(json!({"resources": s.resources.values().map(|(d, _)| d).collect::<Vec<_>>()}))
        } };

        let (s, r) = (this, ready);
        let res_read = move |p: Value| { let (s, r) = (s.clone(), r.clone()); async move {
            guard(&r)?;
            let uri = p.get("uri").and_then(Value::as_str).ok_or_else(|| RpcError::invalid_params("falta `uri`"))?;
            let (def, f) = s.resources.get(uri).ok_or_else(|| RpcError::new(RESOURCE_NOT_FOUND, format!("recurso no encontrado: {uri}")))?;
            let text = f().await.map_err(RpcError::internal)?;
            Ok(json!({"contents": [{"uri": def.uri, "mimeType": def.mime_type, "text": text}]}))
        } };

        PeerBuilder::new()
            .method("initialize", init)
            .method("ping", |_| async { Ok(json!({})) })
            .method("tools/list", tools_list)
            .method("tools/call", tools_call)
            .method("resources/list", res_list)
            .method("resources/read", res_read)
            .notification("notifications/initialized", |_| async {})
            .spawn(transport)
    }
}
