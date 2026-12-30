use serde_json::json;
use std::{fs, sync::Arc};
use tamila_fs::MemFs;
use tamila_tool_api::{Command, ToolContext, ToolError, ToolHost};
use tamila_vcs_repo::{Repo, VersionControlTool};

#[test]
fn version_control_as_a_tool() {
    let d = tempfile::tempdir().unwrap();
    let mut repo = Repo::init(d.path()).unwrap();
    repo.set_author("klard").unwrap();
    let mut host = ToolHost::new(ToolContext { fs: Arc::new(MemFs::new()) });
    host.register(Box::new(VersionControlTool::new(repo))).unwrap();
    let events = host.subscribe(Some(VersionControlTool::ID), 16);
    let call = |h: &mut ToolHost, n: u64, action: &str, args: serde_json::Value| h.dispatch(Command::new(n, VersionControlTool::ID, action, args));

    fs::write(d.path().join("scene.json"), "{}").unwrap();
    let st = call(&mut host, 1, "status", json!(null)).result.unwrap();
    assert_eq!((st[0]["kind"].as_str(), st[0]["path"].as_str()), (Some("added"), Some("scene.json")));
    let id = call(&mut host, 2, "commit", json!({"message": "primero", "code_ref": "abc"})).result.unwrap();
    assert_eq!(id.as_str().unwrap().len(), 64);
    assert_eq!(call(&mut host, 3, "status", json!(null)).result.unwrap(), json!([]));
    let log = call(&mut host, 4, "log", json!({"limit": 5})).result.unwrap();
    assert_eq!((log[0]["message"].as_str(), log[0]["code_ref"].as_str(), log[0]["author"].as_str()), (Some("primero"), Some("abc"), Some("klard")));

    call(&mut host, 5, "create_branch", json!({"name": "feat"})).result.unwrap();
    fs::write(d.path().join("scene.json"), "{\"v\":2}").unwrap();
    assert!(call(&mut host, 6, "autosave", json!(null)).result.unwrap().is_string());
    assert!(call(&mut host, 7, "autosave", json!(null)).result.unwrap().is_null());
    call(&mut host, 8, "commit", json!({"message": "segundo"})).result.unwrap();
    let diff = call(&mut host, 9, "diff", json!({"a": "feat", "b": "HEAD"})).result.unwrap();
    assert_eq!(diff[0]["kind"], "modified");
    let co = call(&mut host, 10, "checkout", json!({"rev": "feat"})).result.unwrap();
    assert_eq!(co["written"], 1);
    assert_eq!(fs::read_to_string(d.path().join("scene.json")).unwrap(), "{}");
    let br = call(&mut host, 11, "branches", json!(null)).result.unwrap();
    assert_eq!(br.as_array().unwrap().iter().filter(|b| b["current"] == true).count(), 1);

    // errores tipados
    assert!(matches!(call(&mut host, 12, "commit", json!({})).result, Err(ToolError::InvalidArgs(_))));
    assert!(matches!(call(&mut host, 13, "commit", json!({"message": "vacío"})).result, Err(ToolError::Failed(_))), "nada que confirmar");
    assert!(matches!(call(&mut host, 14, "checkout", json!({"rev": "no-existe"})).result, Err(ToolError::Failed(_))));
    assert!(matches!(call(&mut host, 15, "rm_rf", json!(null)).result, Err(ToolError::UnknownAction { .. })));

    let kinds: Vec<String> = events.try_iter().map(|e| e.kind).collect();
    for k in ["commit_created", "ref_moved", "autosave_created", "checked_out"] { assert!(kinds.iter().any(|x| x == k), "falta evento {k}: {kinds:?}"); }
}
