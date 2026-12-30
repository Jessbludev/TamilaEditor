//! Contrato de los tools del editor (formatter, shader_editor, macros, version_control…).
//!
//! Reglas de diseño:
//! 1. Los tools **nunca se llaman entre sí**: reciben [`Command`]s y emiten [`Event`]s a través del [`ToolHost`].
//! 2. El host **enruta, no contiene lógica de negocio** (valida destino/acción y reparte eventos).
//! 3. Los tools ven el proyecto solo por el port `tamila_fs::FileSystem` de [`ToolContext`].
//! 4. Comandos = petición/respuesta con `correlation` y un único destinatario; eventos = difusión sin respuesta.
//!
//! Este crate es independiente del transporte: el mismo `ToolHost` puede colgar después de un bus del editor
//! (Zig) o de `tamila-rpc` sin cambiar los tools.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{mpsc, Arc},
};
use tamila_fs::FileSystem;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ToolError {
    #[error("tool desconocido: {0}")]
    UnknownTool(String),
    #[error("{tool} no tiene la acción `{action}`")]
    UnknownAction { tool: String, action: String },
    #[error("argumentos inválidos: {0}")]
    InvalidArgs(String),
    #[error("{0}")]
    Failed(String),
    #[error("id de tool inválido o duplicado: {0}")]
    BadRegistration(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub correlation: u64,
    pub tool: String,
    pub action: String,
    pub args: Value,
}
impl Command {
    pub fn new(correlation: u64, tool: &str, action: &str, args: Value) -> Self { Self { correlation, tool: tool.into(), action: action.into(), args } }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub tool: String,
    pub kind: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub correlation: u64,
    pub result: Result<Value, ToolError>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    pub value: Value,
    pub events: Vec<Event>,
}
impl Output {
    pub fn value(v: Value) -> Self { Self { value: v, events: vec![] } }
    pub fn with_event(mut self, tool: &str, kind: &str, data: Value) -> Self { self.events.push(Event { tool: tool.into(), kind: kind.into(), data }); self }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionInfo {
    pub name: &'static str,
    pub description: &'static str,
}

pub struct ToolContext {
    /// Vista del proyecto (puede ser un VFS con overlays).
    pub fs: Arc<dyn FileSystem>,
}

pub trait Tool: Send {
    /// Id estable `vendor.nombre` (mismas reglas que los ids del store).
    fn id(&self) -> &str;
    fn actions(&self) -> Vec<ActionInfo>;
    fn handle(&mut self, cmd: &Command, ctx: &ToolContext) -> Result<Output, ToolError>;
}

fn valid_id(id: &str) -> bool {
    let segs: Vec<&str> = id.split('.').collect();
    (2..=4).contains(&segs.len())
        && id.len() <= 128
        && segs.iter().all(|s| !s.is_empty() && s.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'))
}

struct Subscriber {
    tool: Option<String>,
    tx: mpsc::SyncSender<Event>,
}

pub struct ToolHost {
    tools: BTreeMap<String, Box<dyn Tool>>,
    ctx: ToolContext,
    subs: Vec<Subscriber>,
}

impl ToolHost {
    pub fn new(ctx: ToolContext) -> Self { Self { tools: BTreeMap::new(), ctx, subs: Vec::new() } }

    pub fn register(&mut self, tool: Box<dyn Tool>) -> Result<(), ToolError> {
        let id = tool.id().to_string();
        if !valid_id(&id) || self.tools.contains_key(&id) { return Err(ToolError::BadRegistration(id)); }
        self.tools.insert(id, tool);
        Ok(())
    }
    pub fn tool_ids(&self) -> Vec<&str> { self.tools.keys().map(String::as_str).collect() }
    pub fn actions_of(&self, tool: &str) -> Option<Vec<ActionInfo>> { self.tools.get(tool).map(|t| t.actions()) }

    /// Suscripción a eventos (de un tool o de todos). Cola **acotada**: si el suscriptor no drena, se descartan
    /// eventos en vez de bloquear al emisor; al soltar el `Receiver` la suscripción se elimina sola.
    pub fn subscribe(&mut self, tool: Option<&str>, capacity: usize) -> mpsc::Receiver<Event> {
        let (tx, rx) = mpsc::sync_channel(capacity.max(1));
        self.subs.push(Subscriber { tool: tool.map(str::to_string), tx });
        rx
    }

    pub fn dispatch(&mut self, cmd: Command) -> Reply {
        let correlation = cmd.correlation;
        let result = self.route(&cmd);
        Reply { correlation, result }
    }

    fn route(&mut self, cmd: &Command) -> Result<Value, ToolError> {
        let tool = self.tools.get_mut(&cmd.tool).ok_or_else(|| ToolError::UnknownTool(cmd.tool.clone()))?;
        if !tool.actions().iter().any(|a| a.name == cmd.action) {
            return Err(ToolError::UnknownAction { tool: cmd.tool.clone(), action: cmd.action.clone() });
        }
        let out = tool.handle(cmd, &self.ctx)?;
        self.publish(out.events);
        Ok(out.value)
    }

    fn publish(&mut self, events: Vec<Event>) {
        for e in events {
            self.subs.retain(|s| {
                if s.tool.as_ref().is_some_and(|t| *t != e.tool) { return true; }
                !matches!(s.tx.try_send(e.clone()), Err(mpsc::TrySendError::Disconnected(_)))
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tamila_fs::MemFs;

    struct Counter { n: i64 }
    impl Tool for Counter {
        fn id(&self) -> &str { "acme.counter" }
        fn actions(&self) -> Vec<ActionInfo> { vec![ActionInfo { name: "add", description: "suma" }, ActionInfo { name: "read_file", description: "lee del proyecto" }] }
        fn handle(&mut self, cmd: &Command, ctx: &ToolContext) -> Result<Output, ToolError> {
            match cmd.action.as_str() {
                "add" => {
                    self.n += cmd.args["by"].as_i64().ok_or_else(|| ToolError::InvalidArgs("falta `by`".into()))?;
                    Ok(Output::value(json!(self.n)).with_event(self.id(), "changed", json!({"n": self.n})))
                }
                "read_file" => {
                    let p = tamila_fs::VPath::parse(cmd.args["path"].as_str().unwrap_or("")).map_err(|e| ToolError::InvalidArgs(e.to_string()))?;
                    let b = ctx.fs.read(&p).map_err(|e| ToolError::Failed(e.to_string()))?;
                    Ok(Output::value(json!(String::from_utf8_lossy(&b))))
                }
                _ => unreachable!("el host valida las acciones"),
            }
        }
    }

    fn host() -> ToolHost { ToolHost::new(ToolContext { fs: Arc::new(MemFs::with_files([("/a.txt", &b"hola"[..])])) }) }

    #[test]
    fn routes_validates_and_correlates() {
        let mut h = host();
        h.register(Box::new(Counter { n: 0 })).unwrap();
        assert!(h.register(Box::new(Counter { n: 0 })).is_err(), "id duplicado");
        assert_eq!(h.tool_ids(), ["acme.counter"]);
        let r = h.dispatch(Command::new(7, "acme.counter", "add", json!({"by": 5})));
        assert_eq!((r.correlation, r.result), (7, Ok(json!(5))));
        assert_eq!(h.dispatch(Command::new(8, "acme.counter", "add", json!({}))).result, Err(ToolError::InvalidArgs("falta `by`".into())));
        assert!(matches!(h.dispatch(Command::new(9, "nope.tool", "x", json!(null))).result, Err(ToolError::UnknownTool(_))));
        assert!(matches!(h.dispatch(Command::new(10, "acme.counter", "explode", json!(null))).result, Err(ToolError::UnknownAction { .. })));
        assert_eq!(h.dispatch(Command::new(11, "acme.counter", "read_file", json!({"path": "/a.txt"}))).result, Ok(json!("hola")), "el tool lee vía el port FileSystem");
    }

    #[test]
    fn events_are_bounded_filtered_and_cleaned() {
        let mut h = host();
        h.register(Box::new(Counter { n: 0 })).unwrap();
        let all = h.subscribe(None, 2);
        let other = h.subscribe(Some("acme.other"), 2);
        let slow = h.subscribe(Some("acme.counter"), 1);
        for _ in 0..3 { h.dispatch(Command::new(1, "acme.counter", "add", json!({"by": 1}))); }
        assert_eq!(all.try_iter().count(), 2, "cola acotada: el 3.º se descartó sin bloquear al emisor");
        assert_eq!(slow.try_iter().count(), 1);
        assert_eq!(other.try_iter().count(), 0, "filtro por tool");
        drop(all);
        h.dispatch(Command::new(2, "acme.counter", "add", json!({"by": 1})));
        assert_eq!(h.subs.len(), 2, "el suscriptor desconectado se elimina");
        for bad in ["", "solo", "Acme.X", "a..b", "acme.x y"] {
            struct T(String);
            impl Tool for T { fn id(&self) -> &str { &self.0 } fn actions(&self) -> Vec<ActionInfo> { vec![] } fn handle(&mut self, _: &Command, _: &ToolContext) -> Result<Output, ToolError> { Ok(Output::default()) } }
            assert!(h.register(Box::new(T(bad.into()))).is_err(), "{bad:?}");
        }
    }
}
