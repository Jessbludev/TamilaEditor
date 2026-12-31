//! ABI C v1 del Micro IDE (ver tool-api/include/tamila_ide_bridge.h).
//! Un handle se usa desde un solo hilo (el de la interfaz).
use std::ffi::{CStr, c_char};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use tamila_build::{BuildError, BuildEvent, BuildGraph, BuildStep, Target, execute_cancellable};
use tamila_goose::GooseCompiler;
use tamila_goose::supervisor::{Supervisor, file_uri};
use tamila_goose::worker::{LspCommand, LspConfig, LspEvent};

const ABI: u32 = 1;
const OK: i32 = 0;
const INVALID: i32 = 1;
const NOT_READY: i32 = 2;
const QUEUE_FULL: i32 = 3;
const TOO_SMALL: i32 = 4;
const INTERNAL: i32 = 5;

#[repr(C)]
pub struct Config {
    struct_size: u32,
    abi_version: u32,
    workspace_root_utf8: *const c_char,
    goose_executable_utf8: *const c_char,
    command_queue_capacity: u32,
    event_queue_capacity: u32,
    shutdown_timeout_ms: u32,
}

#[repr(C)]
pub struct Event {
    struct_size: u32,
    abi_version: u32,
    kind: u32,
    code: u32,
    object_id: u64,
    document_version: u64,
    payload_length: u32,
}

pub struct Handle {
    config: LspConfig,
    lsp: Option<Supervisor>,
    pending: Option<(u32, u32, u64, String)>,
    build: Option<Build>,
}

struct Build {
    cancel: Arc<AtomicBool>,
    events: Receiver<(u32, u32, u64, String)>,
    thread: std::thread::JoinHandle<()>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        if let Some(b) = self.build.take() {
            b.cancel.store(true, Ordering::Release);
            drop(b.events);
            let _ = b.thread.join();
        }
    }
}

const BUILD_RUNNING: u32 = 1;
const BUILD_OK: u32 = 2;
const BUILD_FAILED: u32 = 3;
const BUILD_CANCELLED: u32 = 4;

/// El payload nunca supera el buffer del host.
fn clip(mut text: String) -> String {
    let mut max = 60_000.min(text.len());
    while !text.is_char_boundary(max) {
        max -= 1;
    }
    text.truncate(max);
    text
}

/// `goose build` del archivo guardado, en `<carpeta>/build/`.
fn run_build(goose: PathBuf, source: PathBuf, cancel: Arc<AtomicBool>, tx: SyncSender<(u32, u32, u64, String)>) {
    let state = |code, text: String| {
        let _ = tx.send((3, code, 0, clip(text)));
    };
    let (Some(dir), Some(stem)) = (source.parent(), source.file_stem()) else {
        return state(BUILD_FAILED, "ruta no válida".into());
    };
    if let Err(e) = std::fs::create_dir_all(dir.join("build")) {
        return state(BUILD_FAILED, e.to_string());
    }
    let output = Path::new("build").join(stem);
    let mut graph = BuildGraph::default();
    let step = BuildStep {
        id: "goose-build".into(),
        program: goose,
        args: vec!["build".into(), source.to_string_lossy().into_owned(), "--offline".into(), "-o".into(), output.to_string_lossy().into_owned()],
        cwd: dir.to_owned(),
        dependencies: vec![],
        targets: [Target::Desktop].into_iter().collect(),
        outputs: vec![output.clone()],
    };
    if let Err(e) = graph.add(step) {
        return state(BUILD_FAILED, e.to_string());
    }
    state(BUILD_RUNNING, String::new());
    let result = execute_cancellable(&graph, Target::Desktop, cancel, |event| {
        if let BuildEvent::StepOutput { text, .. } = event {
            let _ = tx.send((4, 0, 0, clip(text)));
        }
    });
    match result {
        Ok(_) => state(BUILD_OK, dir.join(output).display().to_string()),
        Err(BuildError::Cancelled { .. }) => state(BUILD_CANCELLED, String::new()),
        Err(BuildError::Failed { status, .. }) => state(BUILD_FAILED, format!("código {}", status.unwrap_or(-1))),
        Err(e) => state(BUILD_FAILED, e.to_string()),
    }
}

/// # Safety
/// `handle` válido; `path` absoluto terminado en NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_build_start(handle: *mut Handle, path: *const c_char) -> i32 {
    let Some(h) = (unsafe { handle.as_mut() }) else { return INVALID };
    let Some(path) = (unsafe { text(path) }) else { return INVALID };
    if h.build.as_ref().is_some_and(|b| !b.thread.is_finished()) {
        return QUEUE_FULL;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, events) = sync_channel(64);
    let (goose, source, flag) = (h.config.executable.clone(), PathBuf::from(path), cancel.clone());
    let thread = std::thread::spawn(move || run_build(goose, source, flag, tx));
    h.build = Some(Build { cancel, events, thread });
    OK
}

/// # Safety
/// `handle` válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_build_cancel(handle: *mut Handle) -> i32 {
    let Some(h) = (unsafe { handle.as_mut() }) else { return INVALID };
    let Some(build) = &h.build else { return NOT_READY };
    build.cancel.store(true, Ordering::Release);
    OK
}

unsafe fn text<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }.to_str().ok()
}

/// # Safety
/// `config` y `out` deben ser punteros válidos según la cabecera.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_create(config: *const Config, out: *mut *mut Handle) -> i32 {
    let Some(c) = (unsafe { config.as_ref() }) else { return INVALID };
    if out.is_null() || c.abi_version != ABI || (c.struct_size as usize) < size_of::<Config>() {
        return INVALID;
    }
    let Some(root) = (unsafe { text(c.workspace_root_utf8) }) else { return INVALID };
    let Ok(root) = std::fs::canonicalize(root) else { return INVALID };
    let executable = match unsafe { text(c.goose_executable_utf8) } {
        Some(path) => PathBuf::from(path),
        None => match GooseCompiler::discover() {
            Ok(g) => g.executable().to_owned(),
            Err(_) => return NOT_READY,
        },
    };
    let mut lsp = LspConfig { executable, workspace_root: root, ..LspConfig::default() };
    if c.command_queue_capacity > 0 {
        lsp.command_capacity = c.command_queue_capacity as usize;
    }
    if c.event_queue_capacity > 0 {
        lsp.event_capacity = c.event_queue_capacity as usize;
    }
    if c.shutdown_timeout_ms > 0 {
        lsp.shutdown_timeout_ms = u64::from(c.shutdown_timeout_ms);
    }
    let handle = Box::new(Handle { config: lsp, lsp: None, pending: None, build: None });
    unsafe { *out = Box::into_raw(handle) };
    OK
}

/// # Safety
/// `handle` debe venir de `tamila_ide_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_lsp_start(handle: *mut Handle) -> i32 {
    let Some(h) = (unsafe { handle.as_mut() }) else { return INVALID };
    match Supervisor::start(h.config.clone()) {
        Ok(s) => {
            h.lsp = Some(s);
            OK
        }
        Err(_) => INTERNAL,
    }
}

unsafe fn submit(handle: *mut Handle, command: LspCommand) -> i32 {
    let Some(h) = (unsafe { handle.as_mut() }) else { return INVALID };
    let Some(lsp) = &h.lsp else { return NOT_READY };
    match lsp.submit(command) {
        Ok(()) => OK,
        Err(_) => QUEUE_FULL,
    }
}

unsafe fn document(path: *const c_char, data: *const u8, len: usize) -> Option<(String, String)> {
    let uri = file_uri(unsafe { text(path) }?);
    if data.is_null() {
        return None;
    }
    let body = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) }).ok()?;
    Some((uri, body.to_owned()))
}

/// # Safety
/// `path` es una ruta absoluta terminada en NUL; `data` apunta a `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_document_open(handle: *mut Handle, path: *const c_char, data: *const u8, len: usize, version: i64) -> i32 {
    let Some((uri, text)) = (unsafe { document(path, data, len) }) else { return INVALID };
    unsafe { submit(handle, LspCommand::Open { uri, language_id: "goose".into(), version, text }) }
}

/// # Safety
/// Igual que `tamila_ide_document_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_document_change(handle: *mut Handle, path: *const c_char, data: *const u8, len: usize, version: i64) -> i32 {
    let Some((uri, text)) = (unsafe { document(path, data, len) }) else { return INVALID };
    unsafe { submit(handle, LspCommand::Change { uri, version, text }) }
}

/// # Safety
/// `path` terminado en NUL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_document_close(handle: *mut Handle, path: *const c_char) -> i32 {
    let Some(path) = (unsafe { text(path) }) else { return INVALID };
    unsafe { submit(handle, LspCommand::Close { uri: file_uri(path) }) }
}

/// Diagnósticos como líneas `línea\tcolumna\tseveridad\tmensaje` (base 0).
fn flatten(json: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    value
        .as_array()
        .into_iter()
        .flatten()
        .take(200)
        .map(|d| {
            let start = &d["range"]["start"];
            format!(
                "{}\t{}\t{}\t{}\n",
                start["line"].as_u64().unwrap_or(0),
                start["character"].as_u64().unwrap_or(0),
                d["severity"].as_u64().unwrap_or(1),
                d["message"].as_str().unwrap_or("").replace(['\n', '\t'], " "),
            )
        })
        .collect()
}

/// # Safety
/// `event` válido; `payload` apunta a `capacity` bytes; `required` válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_poll_event(handle: *mut Handle, event: *mut Event, payload: *mut u8, capacity: usize, required: *mut usize) -> i32 {
    let (Some(h), Some(out), Some(required)) = (unsafe { handle.as_mut() }, unsafe { event.as_mut() }, unsafe { required.as_mut() }) else {
        return INVALID;
    };
    if h.pending.is_none() {
        h.pending = h.build.as_ref().and_then(|b| b.events.try_recv().ok());
    }
    if h.pending.is_none() {
        let Some(next) = h.lsp.as_ref().and_then(Supervisor::try_event) else { return NOT_READY };
        h.pending = Some(match next {
            LspEvent::State(s) => (1, s as u32, 0, String::new()),
            LspEvent::Diagnostics { version, payload_json, .. } => (2, 0, version.unwrap_or(0).max(0) as u64, flatten(&payload_json)),
            LspEvent::Error { code, message } => (5, code, 0, message),
            LspEvent::Exited { code } => (1, 0, 0, format!("salida {}", code.unwrap_or(-1))),
            LspEvent::ServerMessage { payload_json } => (5, 0, 0, payload_json),
        });
    }
    let Some((kind, code, version, text)) = &h.pending else { return INTERNAL };
    *required = text.len();
    if text.len() > capacity || (payload.is_null() && !text.is_empty()) {
        return TOO_SMALL;
    }
    if !text.is_empty() {
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), payload, text.len()) };
    }
    *out = Event {
        struct_size: size_of::<Event>() as u32,
        abi_version: ABI,
        kind: *kind,
        code: *code,
        object_id: 0,
        document_version: *version,
        payload_length: text.len() as u32,
    };
    h.pending = None;
    OK
}

/// # Safety
/// `handle` nulo o de `tamila_ide_create`; no se reutiliza después.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_ide_destroy(handle: *mut Handle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}
