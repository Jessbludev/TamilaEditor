//! Adaptador de proceso para el compilador Goose (`aardappel/goose`).
//!
//! No implementa el lenguaje ni duplica el compilador: descubre y ejecuta la
//! toolchain oficial con argumentos separados (sin shell), captura diagnósticos
//! y expone el proceso LSP para que el host pueda conectarle un cliente JSON-RPC.

pub mod supervisor;
pub mod worker;

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct GooseCompiler {
    executable: PathBuf,
}

#[derive(Debug)]
pub enum GooseError {
    NotFound,
    Io(io::Error),
    Failed { status: Option<i32>, stdout: String, stderr: String },
}

impl std::fmt::Display for GooseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => write!(f, "No se encontró Goose; configure TAMILA_GOOSE_COMPILER o PATH"),
            Self::Io(e) => write!(f, "No se pudo ejecutar Goose: {e}"),
            Self::Failed { status, stderr, .. } => {
                write!(f, "Goose terminó con código {:?}: {}", status, stderr.trim())
            }
        }
    }
}

impl std::error::Error for GooseError {}

impl From<io::Error> for GooseError {
    fn from(value: io::Error) -> Self { Self::Io(value) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GooseResult {
    pub stdout: String,
    pub stderr: String,
}

impl GooseCompiler {
    /// Descubre Goose usando primero la configuración explícita y luego PATH.
    pub fn discover() -> Result<Self, GooseError> {
        if let Some(path) = std::env::var_os("TAMILA_GOOSE_COMPILER") {
            let candidate = PathBuf::from(path);
            if candidate.is_file() { return Ok(Self { executable: candidate }); }
            return Err(GooseError::NotFound);
        }
        let name = executable_name();
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            let candidate = dir.join(&name);
            if candidate.is_file() { return Ok(Self { executable: candidate }); }
        }
        Err(GooseError::NotFound)
    }

    /// Permite inyectar una ruta explícita en pruebas o configuración del editor.
    pub fn at(path: impl Into<PathBuf>) -> Self { Self { executable: path.into() } }

    pub fn executable(&self) -> &Path { &self.executable }

    pub fn version(&self) -> Result<GooseResult, GooseError> {
        self.run([OsString::from("--version")])
    }

    /// Verificación semántica sin generar binarios. `--offline` evita descargas
    /// implícitas durante diagnósticos del editor.
    pub fn check(&self, source: &Path, offline: bool) -> Result<GooseResult, GooseError> {
        let mut args = vec![OsString::from("check")];
        if offline { args.push(OsString::from("--offline")); }
        args.push(source.as_os_str().to_owned());
        self.run(args)
    }

    /// Emite C y depfile para que Ninja/Make puedan seguir imports de Goose.
    pub fn emit_c(
        &self,
        source: &Path,
        output_c: &Path,
        depfile: Option<&Path>,
    ) -> Result<GooseResult, GooseError> {
        let mut args = vec![OsString::from("-o"), output_c.as_os_str().to_owned()];
        args.push(source.as_os_str().to_owned());
        if let Some(dep) = depfile {
            args.push(OsString::from("--depfile"));
            args.push(dep.as_os_str().to_owned());
        }
        self.run(args)
    }

    /// Inicia el language server oficial. El llamador es responsable del ciclo
    /// de vida y del transporte JSON-RPC sobre stdin/stdout.
    pub fn spawn_lsp(&self) -> Result<Child, GooseError> {
        Ok(Command::new(&self.executable)
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?)
    }

    fn run<I>(&self, args: I) -> Result<GooseResult, GooseError>
    where I: IntoIterator<Item = OsString> {
        let output = Command::new(&self.executable).args(args).output()?;
        decode_output(output)
    }
}

fn decode_output(output: Output) -> Result<GooseResult, GooseError> {
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        Ok(GooseResult { stdout, stderr })
    } else {
        Err(GooseError::Failed { status: output.status.code(), stdout, stderr })
    }
}

fn executable_name() -> OsString {
    if cfg!(windows) { OsString::from("goose.exe") } else { OsString::from("goose") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_name_matches_platform() {
        let name = executable_name();
        if cfg!(windows) { assert_eq!(name, "goose.exe"); }
        else { assert_eq!(name, "goose"); }
    }

    #[test]
    fn explicit_path_is_preserved() {
        let compiler = GooseCompiler::at("/opt/goose/bin/goose");
        assert_eq!(compiler.executable(), Path::new("/opt/goose/bin/goose"));
    }

    #[test]
    fn failed_process_keeps_diagnostics() {
        #[cfg(unix)]
        {
            let output = Command::new("sh").args(["-c", "printf out; printf err >&2; exit 7"]).output().unwrap();
            let error = decode_output(output).unwrap_err();
            match error {
                GooseError::Failed { status, stdout, stderr } => {
                    assert_eq!(status, Some(7));
                    assert_eq!(stdout, "out");
                    assert_eq!(stderr, "err");
                }
                other => panic!("unexpected error: {other}"),
            }
        }
    }
}


/// Cliente LSP síncrono mínimo; ejecutar desde un worker, nunca desde render.
pub struct GooseLsp { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, next_id: u64, initialized: bool, pending: Vec<Value> }
impl GooseLsp {
    pub fn start(compiler: &GooseCompiler) -> Result<Self, GooseError> {
        let mut child = compiler.spawn_lsp()?;
        let input = child.stdin.take().ok_or_else(|| GooseError::Io(io::Error::other("LSP stdin no disponible")))?;
        let output = child.stdout.take().ok_or_else(|| GooseError::Io(io::Error::other("LSP stdout no disponible")))?;
        Ok(Self { child, input, output: BufReader::new(output), next_id: 1, initialized: false, pending: Vec::new() })
    }
    pub fn initialize(&mut self, root_uri: &str) -> Result<Value, GooseError> {
        let result = self.request("initialize", json!({"processId":std::process::id(),"rootUri":root_uri,
            "capabilities":{"textDocument":{"publishDiagnostics":{"relatedInformation":true}},"workspace":{"configuration":true,"workspaceFolders":true}},
            "workspaceFolders":[{"uri":root_uri,"name":"TamilaEditor Lab"}]}))?;
        self.notify("initialized", json!({}))?; self.initialized = true; Ok(result)
    }
    pub fn did_open(&mut self, uri:&str, language_id:&str, version:i64, text:&str)->Result<(),GooseError>{
        self.ensure_initialized()?; self.notify("textDocument/didOpen",json!({"textDocument":{"uri":uri,"languageId":language_id,"version":version,"text":text}}))
    }
    pub fn did_change(&mut self, uri:&str, version:i64, text:&str)->Result<(),GooseError>{
        self.ensure_initialized()?; self.notify("textDocument/didChange",json!({"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}))
    }
    pub fn did_close(&mut self, uri:&str)->Result<(),GooseError>{
        self.ensure_initialized()?; self.notify("textDocument/didClose",json!({"textDocument":{"uri":uri}}))
    }
    /// Devuelve el siguiente mensaje del servidor; el host enruta publishDiagnostics.
    pub fn read_message(&mut self)->Result<Value,GooseError>{ if !self.pending.is_empty() { return Ok(self.pending.remove(0)); } read_lsp_message(&mut self.output) }
    pub fn shutdown(&mut self)->Result<(),GooseError>{
        if self.initialized { let _=self.request("shutdown",Value::Null)?; self.notify("exit",Value::Null)?; self.initialized=false; }
        let _=self.child.wait(); Ok(())
    }
    fn ensure_initialized(&self)->Result<(),GooseError>{if self.initialized{Ok(())}else{Err(GooseError::Io(io::Error::other("LSP no inicializado")))}}
    fn notify(&mut self,method:&str,params:Value)->Result<(),GooseError>{write_lsp_message(&mut self.input,&json!({"jsonrpc":"2.0","method":method,"params":params}))}
    fn request(&mut self,method:&str,params:Value)->Result<Value,GooseError>{
        let id=self.next_id; self.next_id+=1;
        write_lsp_message(&mut self.input,&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        loop { let msg=read_lsp_message(&mut self.output)?;
            if msg.get("id").and_then(Value::as_u64)==Some(id) {
                if let Some(error)=msg.get("error"){return Err(GooseError::Io(io::Error::other(format!("LSP {method}: {error}"))))}
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
            // Preserve notifications such as publishDiagnostics received while waiting.
            self.pending.push(msg);
        }
    }
}
pub(crate) fn write_lsp_message(w:&mut impl Write,v:&Value)->Result<(),GooseError>{
    let body=serde_json::to_vec(v).map_err(|e|GooseError::Io(io::Error::other(e)))?;
    write!(w,"Content-Length: {}\r\n\r\n",body.len())?; w.write_all(&body)?; w.flush()?; Ok(())
}
pub(crate) fn read_lsp_message(r:&mut impl BufRead)->Result<Value,GooseError>{
    let mut length=None;
    loop { let mut line=String::new(); if r.read_line(&mut line)?==0{return Err(GooseError::Io(io::Error::new(io::ErrorKind::UnexpectedEof,"LSP cerró stdout")))}
        if line=="\r\n"||line=="\n"{break} if let Some((k,v))=line.split_once(':'){if k.eq_ignore_ascii_case("content-length"){length=Some(v.trim().parse::<usize>().map_err(|e|GooseError::Io(io::Error::other(e)))?)}}
    }
    let n=length.ok_or_else(||GooseError::Io(io::Error::other("LSP sin Content-Length")))?;
    if n>16*1024*1024{return Err(GooseError::Io(io::Error::other("Mensaje LSP excede 16 MiB")))}
    let mut body=vec![0;n]; r.read_exact(&mut body)?; serde_json::from_slice(&body).map_err(|e|GooseError::Io(io::Error::other(e)))
}

#[cfg(test)]
mod lsp_protocol_tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn content_length_frame_round_trip() {
        let value = json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"diagnostics":[]}});
        let mut wire = Vec::new();
        write_lsp_message(&mut wire, &value).unwrap();
        let decoded = read_lsp_message(&mut Cursor::new(wire)).unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn rejects_missing_content_length() {
        let error = read_lsp_message(&mut Cursor::new(b"Content-Type: application/vscode-jsonrpc\r\n\r\n{}".to_vec())).unwrap_err();
        assert!(error.to_string().contains("Content-Length"));
    }
}


impl Drop for GooseLsp {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
