//! Runtime de plugins WASM.
//!
//! ## ABI (v1)
//! El plugin **exporta**:
//! - `memory`
//! - `tamila_alloc(len: i32) -> i32`: reserva `len` bytes y devuelve el puntero.
//! - `tamila_call(ptr: i32, len: i32) -> i64`: atiende una solicitud (bytes opacos, normalmente JSON)
//!   y devuelve `(out_ptr << 32) | out_len` (0 = respuesta vacía).
//! - opcional `tamila_init()`.
//!
//! El host **ofrece** (módulo `tamila`):
//! - `log(level: i32, ptr: i32, len: i32)`
//! - `host_call(ptr: i32, len: i32) -> i64`: solicitud JSON `{"api": "...", "args": ...}`; respuesta
//!   `{"ok": ...}` o `{"error": "..."}` (mismo empaquetado). Solo pasan las APIs declaradas en
//!   `capabilities.editor_api` del manifiesto; el resto devuelve `capacidad denegada`.
//!
//! No hay WASI ni acceso directo a disco/red: todo lo que el plugin pueda hacer pasa por `host_call`,
//! y es el embebedor ([`HostApi`]) quien lo implementa aplicando `Capabilities::allows_*`.
//!
//! ## Límites
//! Combustible (fuel) por llamada (los bucles infinitos terminan), memoria máxima, tamaño máximo de
//! mensaje y de logs. Tras un trap el plugin queda envenenado y no se reutiliza.
use serde_json::{json, Value};
use std::sync::Arc;
use tamila_manifest::{Kind, Manifest};
use wasmtime::{Caller, Config, Engine, Extern, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, Trap, TypedFunc};

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("el manifiesto no describe un plugin (kind = {0:?})")]
    NotAPlugin(Kind),
    #[error("módulo WASM inválido: {0}")]
    BadModule(String),
    #[error("falta la exportación `{0}` o su firma es incorrecta")]
    MissingExport(&'static str),
    #[error("el plugin agotó su combustible")]
    OutOfFuel,
    #[error("trap del plugin: {0}")]
    Trap(String),
    #[error("mensaje demasiado grande ({0} > {1})")]
    TooLarge(usize, usize),
    #[error("puntero o longitud fuera de la memoria del plugin")]
    BadPointer,
    #[error("el plugin está envenenado tras un error previo")]
    Poisoned,
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
}
pub type Result<T> = std::result::Result<T, HostError>;

/// API del editor expuesta a plugins. `Err(msg)` llega al plugin como `{"error": msg}`.
pub trait HostApi: Send + Sync {
    fn call(&self, plugin_id: &str, api: &str, args: &Value) -> std::result::Result<Value, String>;
}
pub struct NoApi;
impl HostApi for NoApi {
    fn call(&self, _: &str, api: &str, _: &Value) -> std::result::Result<Value, String> { Err(format!("API no implementada: {api}")) }
}

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub fuel_per_call: u64,
    pub max_memory_bytes: usize,
    pub max_message_bytes: usize,
    pub max_logs: usize,
}
impl Default for HostConfig {
    fn default() -> Self { Self { fuel_per_call: 50_000_000, max_memory_bytes: 64 << 20, max_message_bytes: 1 << 20, max_logs: 1000 } }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry { pub level: i32, pub message: String }

struct State {
    limits: StoreLimits,
    api: Arc<dyn HostApi>,
    manifest: Manifest,
    logs: Vec<LogEntry>,
    cfg: HostConfig,
}

pub struct PluginRuntime {
    engine: Engine,
    cfg: HostConfig,
}

impl PluginRuntime {
    pub fn new(cfg: HostConfig) -> Result<Self> {
        let mut c = Config::new();
        c.consume_fuel(true);
        Ok(Self { engine: Engine::new(&c).map_err(|e| HostError::BadModule(e.to_string()))?, cfg })
    }

    pub fn load(&self, manifest: Manifest, wasm: &[u8], api: Arc<dyn HostApi>) -> Result<Plugin> {
        if manifest.kind != Kind::Plugin { return Err(HostError::NotAPlugin(manifest.kind)); }
        if !wasm.starts_with(b"\0asm") { return Err(HostError::BadModule("no es un binario WASM (se rechaza texto WAT)".into())); }
        let bad = |e: wasmtime::Error| HostError::BadModule(e.to_string());
        let module = Module::new(&self.engine, wasm).map_err(bad)?;

        let mut linker: Linker<State> = Linker::new(&self.engine);
        linker.func_wrap("tamila", "log", |mut c: Caller<'_, State>, level: i32, ptr: i32, len: i32| -> wasmtime::Result<()> {
            let bytes = read_guest(&mut c, ptr, len, 4096)?;
            let st = c.data_mut();
            if st.logs.len() < st.cfg.max_logs { st.logs.push(LogEntry { level, message: String::from_utf8_lossy(&bytes).into_owned() }); }
            Ok(())
        }).map_err(bad)?;
        linker.func_wrap("tamila", "host_call", |mut c: Caller<'_, State>, ptr: i32, len: i32| -> wasmtime::Result<i64> {
            let max = c.data().cfg.max_message_bytes;
            let req = read_guest(&mut c, ptr, len, max)?;
            let resp = match serde_json::from_slice::<Value>(&req) {
                Err(e) => json!({"error": format!("JSON inválido: {e}")}),
                Ok(v) => match v.get("api").and_then(Value::as_str) {
                    None => json!({"error": "falta `api`"}),
                    Some(api) if !c.data().manifest.capabilities.allows_editor_api(api) => json!({"error": format!("capacidad denegada: {api}")}),
                    Some(api) => {
                        let st = c.data();
                        match st.api.call(&st.manifest.id, api, v.get("args").unwrap_or(&Value::Null)) {
                            Ok(r) => json!({"ok": r}),
                            Err(e) => json!({"error": e}),
                        }
                    }
                },
            };
            write_guest(&mut c, &serde_json::to_vec(&resp)?)
        }).map_err(bad)?;

        let limits = StoreLimitsBuilder::new().memory_size(self.cfg.max_memory_bytes).instances(1).memories(1).tables(4).table_elements(100_000).trap_on_grow_failure(false).build();
        let mut store = Store::new(&self.engine, State { limits, api, manifest: manifest.clone(), logs: Vec::new(), cfg: self.cfg.clone() });
        store.limiter(|s| &mut s.limits);
        store.set_fuel(self.cfg.fuel_per_call).map_err(bad)?;
        let instance = linker.instantiate(&mut store, &module).map_err(bad)?;

        let memory = instance.get_memory(&mut store, "memory").ok_or(HostError::MissingExport("memory"))?;
        let alloc = instance.get_typed_func::<i32, i32>(&mut store, "tamila_alloc").map_err(|_| HostError::MissingExport("tamila_alloc"))?;
        let call = instance.get_typed_func::<(i32, i32), i64>(&mut store, "tamila_call").map_err(|_| HostError::MissingExport("tamila_call"))?;
        let mut plugin = Plugin { store, _instance: instance, memory, alloc, call, manifest, fuel: self.cfg.fuel_per_call, max_msg: self.cfg.max_message_bytes, poisoned: false };
        if let Ok(init) = plugin._instance.get_typed_func::<(), ()>(&mut plugin.store, "tamila_init") {
            plugin.store.set_fuel(plugin.fuel).map_err(bad)?;
            init.call(&mut plugin.store, ()).map_err(|e| classify(&e))?;
        }
        Ok(plugin)
    }
}

fn classify(e: &wasmtime::Error) -> HostError {
    match e.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => HostError::OutOfFuel,
        _ => HostError::Trap(format!("{e:#}")),
    }
}

fn guest_memory(c: &mut Caller<'_, State>) -> wasmtime::Result<Memory> {
    c.get_export("memory").and_then(Extern::into_memory).ok_or_else(|| wasmtime::Error::msg("el plugin no exporta `memory`"))
}

fn read_guest(c: &mut Caller<'_, State>, ptr: i32, len: i32, max: usize) -> wasmtime::Result<Vec<u8>> {
    if ptr < 0 || len < 0 || len as usize > max { return Err(wasmtime::Error::msg("puntero o longitud inválidos")); }
    let mem = guest_memory(c)?;
    let (p, l) = (ptr as usize, len as usize);
    mem.data(&*c).get(p..p.checked_add(l).ok_or_else(|| wasmtime::Error::msg("overflow"))?).map(<[u8]>::to_vec).ok_or_else(|| wasmtime::Error::msg("lectura fuera de la memoria del plugin"))
}

/// Reserva memoria en el guest (llamando a su `tamila_alloc`), copia `bytes` y devuelve `(ptr<<32)|len`.
fn write_guest(c: &mut Caller<'_, State>, bytes: &[u8]) -> wasmtime::Result<i64> {
    if bytes.is_empty() { return Ok(0); }
    if bytes.len() > c.data().cfg.max_message_bytes { return Err(wasmtime::Error::msg("respuesta demasiado grande")); }
    let alloc = c.get_export("tamila_alloc").and_then(Extern::into_func).ok_or_else(|| wasmtime::Error::msg("falta tamila_alloc"))?.typed::<i32, i32>(&*c)?;
    let ptr = alloc.call(&mut *c, bytes.len() as i32)?;
    let mem = guest_memory(c)?;
    if ptr < 0 { return Err(wasmtime::Error::msg("tamila_alloc devolvió un puntero negativo")); }
    mem.write(&mut *c, ptr as usize, bytes).map_err(|_| wasmtime::Error::msg("escritura fuera de la memoria del plugin"))?;
    Ok(((ptr as u32 as i64) << 32) | bytes.len() as u32 as i64)
}

pub struct Plugin {
    store: Store<State>,
    _instance: Instance,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    call: TypedFunc<(i32, i32), i64>,
    manifest: Manifest,
    fuel: u64,
    max_msg: usize,
    poisoned: bool,
}

impl Plugin {
    pub fn manifest(&self) -> &Manifest { &self.manifest }
    pub fn is_poisoned(&self) -> bool { self.poisoned }
    /// Combustible consumido por la última llamada.
    pub fn last_fuel_used(&self) -> u64 { self.fuel - self.store.get_fuel().unwrap_or(0) }
    pub fn take_logs(&mut self) -> Vec<LogEntry> { std::mem::take(&mut self.store.data_mut().logs) }

    pub fn call(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        if self.poisoned { return Err(HostError::Poisoned); }
        if request.len() > self.max_msg { return Err(HostError::TooLarge(request.len(), self.max_msg)); }
        let r = self.call_inner(request);
        if matches!(r, Err(HostError::OutOfFuel | HostError::Trap(_) | HostError::BadPointer)) { self.poisoned = true; }
        r
    }

    fn call_inner(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        self.store.set_fuel(self.fuel).map_err(|e| HostError::Trap(e.to_string()))?;
        let len = request.len() as i32;
        let ptr = self.alloc.call(&mut self.store, len).map_err(|e| classify(&e))?;
        if ptr < 0 { return Err(HostError::BadPointer); }
        self.memory.write(&mut self.store, ptr as usize, request).map_err(|_| HostError::BadPointer)?;
        let packed = self.call.call(&mut self.store, (ptr, len)).map_err(|e| classify(&e))? as u64;
        let (optr, olen) = ((packed >> 32) as usize, (packed & 0xFFFF_FFFF) as usize);
        if olen == 0 { return Ok(Vec::new()); }
        if olen > self.max_msg { return Err(HostError::TooLarge(olen, self.max_msg)); }
        self.memory.data(&self.store).get(optr..optr.checked_add(olen).ok_or(HostError::BadPointer)?).map(<[u8]>::to_vec).ok_or(HostError::BadPointer)
    }

    pub fn call_json(&mut self, request: &Value) -> Result<Value> {
        let out = self.call(&serde_json::to_vec(request)?)?;
        if out.is_empty() { return Ok(Value::Null); }
        Ok(serde_json::from_slice(&out)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(apis: &[&str], kind: &str) -> Manifest {
        let api = apis.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(",");
        let extra = if kind == "mcp" { "\n[mcp.transport]\ntype=\"stdio\"\ncommand=\"x\"" } else { "" };
        let entry = if kind == "plugin" { "p.wasm" } else { "README.md" };
        Manifest::parse(&format!("id=\"acme.t\"\nname=\"T\"\nversion=\"1.0.0\"\nkind=\"{kind}\"\nentry=\"{entry}\"\n[capabilities]\neditor_api=[{api}]{extra}")).unwrap()
    }
    fn wasm(body: &str) -> Vec<u8> {
        wat::parse_str(format!(r#"(module
          (import "tamila" "log" (func $log (param i32 i32 i32)))
          (import "tamila" "host_call" (func $host (param i32 i32) (result i64)))
          (memory (export "memory") 2)
          (global $heap (mut i32) (i32.const 1024))
          (func (export "tamila_alloc") (param $n i32) (result i32) (local $p i32)
            (local.set $p (global.get $heap)) (global.set $heap (i32.add (global.get $heap) (local.get $n))) (local.get $p))
          {body})"#)).unwrap()
    }
    const ECHO: &str = r#"(func (export "tamila_call") (param $p i32) (param $n i32) (result i64)
        (call $log (i32.const 2) (local.get $p) (local.get $n))
        (i64.or (i64.shl (i64.extend_i32_u (local.get $p)) (i64.const 32)) (i64.extend_i32_u (local.get $n))))"#;
    const PROXY: &str = r#"(func (export "tamila_call") (param $p i32) (param $n i32) (result i64) (call $host (local.get $p) (local.get $n)))"#;
    fn rt() -> PluginRuntime { PluginRuntime::new(HostConfig::default()).unwrap() }

    struct Scene;
    impl HostApi for Scene {
        fn call(&self, plugin: &str, api: &str, args: &Value) -> std::result::Result<Value, String> {
            match api { "scene.query" => Ok(json!({"plugin": plugin, "n": 3, "args": args})), _ => Err("boom".into()) }
        }
    }

    #[test]
    fn echo_and_logs() {
        let mut p = rt().load(manifest(&[], "plugin"), &wasm(ECHO), Arc::new(NoApi)).unwrap();
        assert_eq!(p.call(b"hola").unwrap(), b"hola");
        assert_eq!(p.call_json(&json!({"a": [1, 2]})).unwrap(), json!({"a": [1, 2]}));
        assert_eq!(p.call(b"").unwrap(), b"");
        let logs = p.take_logs();
        assert_eq!(logs[0], LogEntry { level: 2, message: "hola".into() });
        assert!(p.take_logs().is_empty());
        assert!(p.last_fuel_used() > 0);
    }

    #[test]
    fn capabilities_gate_host_calls() {
        let mut p = rt().load(manifest(&["scene.query", "scene.fail"], "plugin"), &wasm(PROXY), Arc::new(Scene)).unwrap();
        assert_eq!(p.call_json(&json!({"api": "scene.query", "args": {"x": 1}})).unwrap(), json!({"ok": {"plugin": "acme.t", "n": 3, "args": {"x": 1}}}));
        assert_eq!(p.call_json(&json!({"api": "scene.fail"})).unwrap(), json!({"error": "boom"}));
        assert_eq!(p.call_json(&json!({"api": "fs.delete_all"})).unwrap(), json!({"error": "capacidad denegada: fs.delete_all"}), "API no declarada en el manifiesto");
        assert_eq!(p.call_json(&json!({"nope": 1})).unwrap(), json!({"error": "falta `api`"}));
        assert!(p.call(b"{no json").unwrap().starts_with(br#"{"error":"JSON inv"#));
        assert!(!p.is_poisoned(), "errores de aplicación no envenenan al plugin");
    }

    #[test]
    fn fuel_stops_infinite_loops_and_poisons() {
        let w = wasm(r#"(func (export "tamila_call") (param i32 i32) (result i64) (loop $l (br $l)) (i64.const 0))"#);
        let mut p = PluginRuntime::new(HostConfig { fuel_per_call: 100_000, ..Default::default() }).unwrap().load(manifest(&[], "plugin"), &w, Arc::new(NoApi)).unwrap();
        assert!(matches!(p.call(b"x"), Err(HostError::OutOfFuel)));
        assert!(p.is_poisoned());
        assert!(matches!(p.call(b"x"), Err(HostError::Poisoned)));
    }

    #[test]
    fn traps_and_bad_pointers() {
        let trap = wasm(r#"(func (export "tamila_call") (param i32 i32) (result i64) unreachable)"#);
        let mut p = rt().load(manifest(&[], "plugin"), &trap, Arc::new(NoApi)).unwrap();
        assert!(matches!(p.call(b"x"), Err(HostError::Trap(_))));
        // devuelve un puntero fuera de la memoria
        let oob = wasm(r#"(func (export "tamila_call") (param i32 i32) (result i64) (i64.const 0xFFFFFF0000000064))"#);
        let mut p = rt().load(manifest(&[], "plugin"), &oob, Arc::new(NoApi)).unwrap();
        assert!(matches!(p.call(b"x"), Err(HostError::BadPointer)));
        // respuesta mayor que el máximo
        let big = wasm(r#"(func (export "tamila_call") (param i32 i32) (result i64) (i64.const 0x0000040000FFFFFF))"#);
        let mut p = rt().load(manifest(&[], "plugin"), &big, Arc::new(NoApi)).unwrap();
        assert!(matches!(p.call(b"x"), Err(HostError::TooLarge(..))));
        // solicitud mayor que el máximo
        let mut p = PluginRuntime::new(HostConfig { max_message_bytes: 8, ..Default::default() }).unwrap().load(manifest(&[], "plugin"), &wasm(ECHO), Arc::new(NoApi)).unwrap();
        assert!(matches!(p.call(&[0; 9]), Err(HostError::TooLarge(9, 8))));
    }

    #[test]
    fn load_rejections() {
        let ok = wasm(ECHO);
        assert!(matches!(rt().load(manifest(&[], "mcp"), &ok, Arc::new(NoApi)), Err(HostError::NotAPlugin(Kind::Mcp))));
        assert!(matches!(rt().load(manifest(&[], "plugin"), b"(module)", Arc::new(NoApi)), Err(HostError::BadModule(_))), "WAT en texto no se acepta");
        assert!(matches!(rt().load(manifest(&[], "plugin"), b"\0asm\x01\0\0\0garbage", Arc::new(NoApi)), Err(HostError::BadModule(_))));
        // sin exportaciones requeridas
        let none = wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap();
        assert!(matches!(rt().load(manifest(&[], "plugin"), &none, Arc::new(NoApi)), Err(HostError::MissingExport("tamila_alloc"))));
        // importa algo que el host no ofrece (p. ej. WASI): no instancia
        let wasi = wat::parse_str(r#"(module (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32))) (memory (export "memory") 1))"#).unwrap();
        assert!(matches!(rt().load(manifest(&[], "plugin"), &wasi, Arc::new(NoApi)), Err(HostError::BadModule(_))));
        // memoria inicial mayor que el límite
        let fat = wat::parse_str(r#"(module (memory (export "memory") 64))"#).unwrap();
        let small = PluginRuntime::new(HostConfig { max_memory_bytes: 1 << 20, ..Default::default() }).unwrap();
        assert!(matches!(small.load(manifest(&[], "plugin"), &fat, Arc::new(NoApi)), Err(HostError::BadModule(_))));
    }

    #[test]
    fn init_runs_and_can_trap() {
        let with_init = wasm(&format!(r#"{ECHO} (func (export "tamila_init") (call $log (i32.const 1) (i32.const 8) (i32.const 0)))"#));
        let mut p = rt().load(manifest(&[], "plugin"), &with_init, Arc::new(NoApi)).unwrap();
        assert_eq!(p.take_logs().len(), 1);
        let bad_init = wasm(&format!(r#"{ECHO} (func (export "tamila_init") unreachable)"#));
        assert!(matches!(rt().load(manifest(&[], "plugin"), &bad_init, Arc::new(NoApi)), Err(HostError::Trap(_))));
    }
}
