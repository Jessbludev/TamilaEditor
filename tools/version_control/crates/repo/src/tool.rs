use crate::{CodeRef, CommitOptions, Repo, RepoError, RepoEvent};
use serde_json::{json, Value};
use tamila_tool_api::{ActionInfo, Command, Output, Tool, ToolContext, ToolError};
use tamila_vcs_core::Change;

/// El repo como `Tool` del editor: solo traduce comandos JSON a llamadas de [`Repo`] y eventos de
/// [`RepoEvent`] a eventos del host. No contiene lógica de versionado.
pub struct VersionControlTool {
    repo: Repo,
}

impl VersionControlTool {
    pub const ID: &'static str = "tamila.version-control";
    pub fn new(repo: Repo) -> Self { Self { repo } }
    pub fn repo(&self) -> &Repo { &self.repo }
}

fn err(e: RepoError) -> ToolError {
    match e {
        RepoError::InvalidArgument(m) => ToolError::InvalidArgs(m),
        e => ToolError::Failed(e.to_string()),
    }
}
fn arg_str<'a>(a: &'a Value, k: &str) -> Result<&'a str, ToolError> { a.get(k).and_then(Value::as_str).ok_or_else(|| ToolError::InvalidArgs(format!("falta `{k}` (string)"))) }
fn changes(cs: Vec<Change>) -> Value {
    Value::Array(cs.into_iter().map(|c| match c {
        Change::Added { path, blob } => json!({"kind": "added", "path": path, "blob": blob.to_hex()}),
        Change::Modified { path, old, new } => json!({"kind": "modified", "path": path, "old": old.to_hex(), "new": new.to_hex()}),
        Change::Deleted { path, blob } => json!({"kind": "deleted", "path": path, "blob": blob.to_hex()}),
    }).collect())
}

impl Tool for VersionControlTool {
    fn id(&self) -> &str { Self::ID }

    fn actions(&self) -> Vec<ActionInfo> {
        vec![
            ActionInfo { name: "status", description: "Cambios del árbol de trabajo respecto a HEAD" },
            ActionInfo { name: "commit", description: "Crea un commit {message, code_ref?}" },
            ActionInfo { name: "autosave", description: "Guarda el estado en el shadow-ref de autosave" },
            ActionInfo { name: "log", description: "Historial desde HEAD {limit?}" },
            ActionInfo { name: "checkout", description: "Materializa una revisión {rev, force?}" },
            ActionInfo { name: "branches", description: "Lista las ramas" },
            ActionInfo { name: "create_branch", description: "Crea una rama {name, at?}" },
            ActionInfo { name: "diff", description: "Diferencias entre dos revisiones {a, b}" },
        ]
    }

    fn handle(&mut self, cmd: &Command, _ctx: &ToolContext) -> Result<Output, ToolError> {
        let a = &cmd.args;
        let value = match cmd.action.as_str() {
            "status" => changes(self.repo.status().map_err(err)?),
            "commit" => {
                let code_ref = a.get("code_ref").and_then(Value::as_str).map_or(CodeRef::Auto, |s| CodeRef::Explicit(s.to_string()));
                json!(self.repo.commit(arg_str(a, "message")?, CommitOptions { code_ref, allow_empty: false }).map_err(err)?.to_hex())
            }
            "autosave" => self.repo.autosave().map_err(err)?.map_or(Value::Null, |h| json!(h.to_hex())),
            "log" => {
                let limit = a.get("limit").and_then(Value::as_u64).unwrap_or(20).min(10_000) as usize;
                Value::Array(self.repo.log(limit).map_err(err)?.into_iter().map(|(h, c)| json!({
                    "id": h.to_hex(), "message": c.message, "author": c.author, "timestamp": c.timestamp,
                    "parents": c.parents.iter().map(|p| p.to_hex()).collect::<Vec<_>>(), "code_ref": c.code_ref,
                })).collect())
            }
            "checkout" => {
                let s = self.repo.checkout(arg_str(a, "rev")?, a.get("force").and_then(Value::as_bool).unwrap_or(false)).map_err(err)?;
                json!({"written": s.written, "removed": s.removed})
            }
            "branches" => Value::Array(self.repo.list_branches().map_err(err)?.into_iter().map(|b| json!({"name": b.name, "commit": b.commit.to_hex(), "current": b.current})).collect()),
            "create_branch" => json!(self.repo.create_branch(arg_str(a, "name")?, a.get("at").and_then(Value::as_str)).map_err(err)?.to_hex()),
            "diff" => changes(self.repo.diff(arg_str(a, "a")?, arg_str(a, "b")?).map_err(err)?),
            _ => unreachable!("el host valida las acciones"),
        };
        let mut out = Output::value(value);
        for e in self.repo.poll_events() {
            let (kind, data) = match e {
                RepoEvent::CommitCreated { id, branch } => ("commit_created", json!({"id": id.to_hex(), "branch": branch})),
                RepoEvent::AutosaveCreated { id } => ("autosave_created", json!({"id": id.to_hex()})),
                RepoEvent::RefMoved { name, from, to } => ("ref_moved", json!({"name": name, "from": from.map(|h| h.to_hex()), "to": to.map(|h| h.to_hex())})),
                RepoEvent::CheckedOut { target, branch } => ("checked_out", json!({"target": target.to_hex(), "branch": branch})),
                RepoEvent::GcFinished { removed, freed_bytes } => ("gc_finished", json!({"removed": removed, "freed_bytes": freed_bytes})),
            };
            out = out.with_event(Self::ID, kind, data);
        }
        Ok(out)
    }
}
