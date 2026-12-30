//! Supervisor LSP: un hilo es dueño del proceso y de stdin, otro lee stdout.
//! El llamante solo encola comandos y drena eventos; nada de esto bloquea.
use crate::worker::{LspCommand, LspConfig, LspEvent, LspState};
use crate::{read_lsp_message, write_lsp_message};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::BufReader;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const INIT_TIMEOUT: Duration = Duration::from_secs(10);

enum Msg {
    Command(LspCommand),
    Server(Value),
    Eof,
}

pub struct Supervisor {
    tx: Sender<Msg>,
    queued: Arc<AtomicUsize>,
    capacity: usize,
    events: Receiver<LspEvent>,
    child: Arc<Mutex<Child>>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    timeout: Duration,
}

impl Supervisor {
    pub fn start(config: LspConfig) -> std::io::Result<Self> {
        let mut child = Command::new(&config.executable)
            .arg("lsp")
            .current_dir(&config.workspace_root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let missing = || std::io::Error::other("pipes LSP no disponibles");
        let input = child.stdin.take().ok_or_else(missing)?;
        let output = child.stdout.take().ok_or_else(missing)?;
        let child = Arc::new(Mutex::new(child));
        let (tx, rx) = channel();
        let (event_tx, events) = sync_channel(config.event_capacity.max(8));
        let (done_tx, done) = channel();
        let queued = Arc::new(AtomicUsize::new(0));

        let reader_tx = tx.clone();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Ok(message) = read_lsp_message(&mut output) {
                if reader_tx.send(Msg::Server(message)).is_err() {
                    return;
                }
            }
            let _ = reader_tx.send(Msg::Eof);
        });

        let timeout = Duration::from_millis(config.shutdown_timeout_ms);
        let mut session = Session {
            input,
            rx,
            events: event_tx,
            queued: queued.clone(),
            child: child.clone(),
            timeout,
        };
        let root = file_uri(&config.workspace_root.to_string_lossy());
        let thread = std::thread::spawn(move || {
            session.run(&root);
            let _ = done_tx.send(());
        });
        Ok(Self {
            tx,
            queued,
            capacity: config.command_capacity.max(1),
            events,
            child,
            done,
            thread: Some(thread),
            timeout,
        })
    }

    /// Devuelve el comando si la cola está llena o el supervisor terminó.
    pub fn submit(&self, command: LspCommand) -> Result<(), LspCommand> {
        if self.queued.load(Ordering::Acquire) >= self.capacity {
            return Err(command);
        }
        self.queued.fetch_add(1, Ordering::AcqRel);
        self.tx.send(Msg::Command(command)).map_err(|e| match e.0 {
            Msg::Command(c) => c,
            _ => LspCommand::Stop,
        })
    }

    pub fn try_event(&self) -> Option<LspEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Command(LspCommand::Stop));
        // Cierre ordenado; si no responde, se mata el proceso.
        if self.done.recv_timeout(self.timeout * 2).is_err() {
            if let Ok(mut child) = self.child.lock() {
                let _ = child.kill();
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Session {
    input: ChildStdin,
    rx: Receiver<Msg>,
    events: SyncSender<LspEvent>,
    queued: Arc<AtomicUsize>,
    child: Arc<Mutex<Child>>,
    timeout: Duration,
}

impl Session {
    fn emit(&self, event: LspEvent) {
        let _ = self.events.try_send(event);
    }

    fn send(&mut self, value: Value) -> bool {
        write_lsp_message(&mut self.input, &value).is_ok()
    }

    fn run(&mut self, root: &str) {
        self.emit(LspEvent::State(LspState::Initializing));
        let mut waiting = VecDeque::new();
        if self.initialize(root, &mut waiting) {
            self.emit(LspEvent::State(LspState::Ready));
            let stopped = self.serve(waiting);
            if stopped {
                self.shutdown();
                self.emit(LspEvent::State(LspState::Stopped));
            } else {
                self.emit(LspEvent::State(LspState::Failed));
            }
        } else {
            self.emit(LspEvent::Error { code: 1, message: "initialize sin respuesta".into() });
            self.emit(LspEvent::State(LspState::Failed));
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let code = child.wait().ok().and_then(|s| s.code());
            self.emit(LspEvent::Exited { code });
        }
    }

    fn initialize(&mut self, root: &str, waiting: &mut VecDeque<LspCommand>) -> bool {
        let request = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "processId": std::process::id(), "rootUri": root,
            "capabilities": {"textDocument": {"publishDiagnostics": {}}}}});
        if !self.send(request) {
            return false;
        }
        let deadline = Instant::now() + INIT_TIMEOUT;
        loop {
            match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Msg::Server(m)) if m["id"] == 1 && m.get("method").is_none() => {
                    return m.get("error").is_none()
                        && self.send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}));
                }
                Ok(Msg::Server(m)) => self.route(m),
                Ok(Msg::Command(LspCommand::Stop)) | Ok(Msg::Eof) | Err(_) => return false,
                Ok(Msg::Command(c)) => waiting.push_back(c),
            }
        }
    }

    /// `true` si terminó por Stop; `false` si el servidor cayó.
    fn serve(&mut self, mut waiting: VecDeque<LspCommand>) -> bool {
        loop {
            let message = match waiting.pop_front() {
                Some(c) => Msg::Command(c),
                None => match self.rx.recv() {
                    Ok(m) => m,
                    Err(_) => return true,
                },
            };
            let ok = match message {
                Msg::Command(LspCommand::Stop) => return true,
                Msg::Command(c) => {
                    self.queued.fetch_sub(1, Ordering::AcqRel);
                    self.command(c)
                }
                Msg::Server(m) => {
                    self.route(m);
                    true
                }
                Msg::Eof => false,
            };
            if !ok {
                return false;
            }
        }
    }

    fn command(&mut self, command: LspCommand) -> bool {
        let (method, params) = match command {
            LspCommand::Open { uri, language_id, version, text } => (
                "textDocument/didOpen",
                json!({"textDocument":{"uri":uri,"languageId":language_id,"version":version,"text":text}}),
            ),
            LspCommand::Change { uri, version, text } => (
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}),
            ),
            LspCommand::Close { uri } => {
                ("textDocument/didClose", json!({"textDocument":{"uri":uri}}))
            }
            LspCommand::Stop => return true,
        };
        self.send(json!({"jsonrpc":"2.0","method":method,"params":params}))
    }

    fn route(&mut self, m: Value) {
        if m["method"] == "textDocument/publishDiagnostics" {
            self.emit(LspEvent::Diagnostics {
                uri: m["params"]["uri"].as_str().unwrap_or_default().to_owned(),
                version: m["params"]["version"].as_i64(),
                payload_json: m["params"]["diagnostics"].to_string(),
            });
        } else if m.get("id").is_some() && m.get("method").is_some() {
            // Petición del servidor: responder para no dejarlo esperando.
            let result = m["params"]["items"]
                .as_array()
                .map_or(Value::Null, |items| Value::Array(vec![Value::Null; items.len()]));
            self.send(json!({"jsonrpc":"2.0","id":m["id"],"result":result}));
        }
    }

    fn shutdown(&mut self) {
        if !self.send(json!({"jsonrpc":"2.0","id":2,"method":"shutdown"})) {
            return;
        }
        let deadline = Instant::now() + self.timeout;
        loop {
            match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Msg::Server(m)) if m["id"] == 2 => break,
                Ok(Msg::Eof) | Err(RecvTimeoutError::Disconnected | RecvTimeoutError::Timeout) => break,
                Ok(_) => {}
            }
        }
        self.send(json!({"jsonrpc":"2.0","method":"exit"}));
    }
}

/// `file://` con codificación porcentual de los bytes no seguros.
pub fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn uri_encodes_spaces() {
        assert_eq!(file_uri("/a b/c.goose"), "file:///a%20b/c.goose");
    }

    #[test]
    fn hung_server_does_not_block_drop() {
        let script = std::env::temp_dir().join(format!("tamila-hung-{}.sh", std::process::id()));
        std::fs::write(&script, "#!/bin/sh\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let config = LspConfig {
            executable: script.clone(),
            workspace_root: std::env::temp_dir(),
            shutdown_timeout_ms: 200,
            ..LspConfig::default()
        };
        let started = Instant::now();
        drop(Supervisor::start(config).unwrap());
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_file(script);
    }
}
