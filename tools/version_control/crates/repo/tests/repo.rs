use std::{fs, path::Path, sync::Arc, time::Duration};
use tamila_compressor::Chunker;
use tamila_fs::{FileSystem, NodeKind, TreeIndex, VPath, Vfs};
use tamila_vcs_repo::*;
use tamila_vcs_store::DensifyOptions;

fn project() -> (tempfile::TempDir, Repo) {
    let d = tempfile::tempdir().unwrap();
    let mut r = Repo::init(d.path()).unwrap();
    r.set_chunker(Chunker::Cdc { min: 512, avg: 2048, max: 8192 });
    r.set_author("klard").unwrap();
    (d, r)
}
fn w(root: &Path, rel: &str, data: impl AsRef<[u8]>) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}
fn rd(root: &Path, rel: &str) -> Vec<u8> { fs::read(root.join(rel)).unwrap() }
fn commit(r: &mut Repo, msg: &str) -> Hash { r.commit(msg, CommitOptions { code_ref: CodeRef::None, allow_empty: false }).unwrap() }
fn noise(n: usize, seed: u32) -> Vec<u8> { let mut x = seed; (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x >> 8) as u8 }).collect() }
fn kinds(cs: &[Change]) -> Vec<String> {
    cs.iter().map(|c| format!("{}:{}", match c { Change::Added { .. } => "A", Change::Modified { .. } => "M", Change::Deleted { .. } => "D" }, c.path())).collect()
}

#[test]
fn basic_flow_status_commit_log_diff() {
    let (d, mut r) = project();
    assert_eq!(r.head().unwrap(), Head::Branch { name: "main".into(), commit: None });
    assert!(r.status().unwrap().is_empty() && r.log(10).unwrap().is_empty());
    assert!(matches!(r.commit("x", CommitOptions::default()), Err(RepoError::NothingToCommit)));
    assert!(matches!(r.resolve("HEAD"), Err(RepoError::Unborn)));

    w(d.path(), "a.txt", "uno");
    w(d.path(), "assets/t.bin", noise(30_000, 1));
    assert_eq!(kinds(&r.status().unwrap()), ["A:a.txt", "A:assets/t.bin"]);
    let c1 = commit(&mut r, "primero");
    assert!(r.status().unwrap().is_empty());
    assert!(matches!(r.commit("otra vez", CommitOptions::default()), Err(RepoError::NothingToCommit)));
    assert!(matches!(r.commit("  ", CommitOptions::default()), Err(RepoError::InvalidArgument(_))), "mensaje vacío");

    w(d.path(), "a.txt", "dos");
    fs::remove_file(d.path().join("assets/t.bin")).unwrap();
    assert_eq!(kinds(&r.status().unwrap()), ["M:a.txt", "D:assets/t.bin"]);
    let c2 = commit(&mut r, "segundo");

    let log = r.log(10).unwrap();
    assert_eq!(log.iter().map(|(_, c)| c.message.as_str()).collect::<Vec<_>>(), ["segundo", "primero"]);
    assert_eq!((log[0].0, log[0].1.parents.clone(), log[0].1.author.as_str()), (c2, vec![c1], "klard"));
    assert_eq!(kinds(&r.diff(&c1.to_hex(), "HEAD").unwrap()), ["M:a.txt", "D:assets/t.bin"]);
    assert!(r.diff("HEAD", "main").unwrap().is_empty());
    assert_eq!(r.read_file_at(&c1.to_hex(), "a.txt").unwrap(), b"uno");
    assert_eq!(r.read_file_at("main", "/a.txt").unwrap(), b"dos");
    assert!(r.read_file_at("main", "nope").is_err() && r.resolve("zzz").is_err());

    let ev = r.poll_events();
    assert!(ev.iter().any(|e| matches!(e, RepoEvent::CommitCreated { id, branch } if *id == c1 && branch.as_deref() == Some("main"))));
    assert!(ev.iter().any(|e| matches!(e, RepoEvent::RefMoved { to: Some(t), .. } if *t == c2)));
    assert!(r.poll_events().is_empty(), "poll drena");
}

#[test]
fn same_size_edit_right_after_commit_is_detected() {
    let (d, mut r) = project();
    w(d.path(), "f.bin", "aaaaaaaa");
    commit(&mut r, "c1");
    assert!(r.status().unwrap().is_empty());
    w(d.path(), "f.bin", "bbbbbbbb"); // mismo tamaño, inmediatamente después (regla racy-clean)
    assert_eq!(kinds(&r.status().unwrap()), ["M:f.bin"]);
    commit(&mut r, "c2");
    assert_eq!(r.read_file_at("HEAD", "f.bin").unwrap(), b"bbbbbbbb");
}

#[test]
fn checkout_restores_tree_safely() {
    let (d, mut r) = project();
    let root = d.path();
    w(root, "a.txt", "one");
    w(root, "tool.sh", "#!/bin/sh\n");
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; fs::set_permissions(root.join("tool.sh"), fs::Permissions::from_mode(0o755)).unwrap(); }
    w(root, "dir/x.bin", noise(20_000, 2));
    let c1 = commit(&mut r, "v1");
    r.tag("v1", None).unwrap();
    assert!(matches!(r.tag("v1", None), Err(RepoError::TagExists(_))), "tags inmutables");

    w(root, "a.txt", "two");
    fs::remove_file(root.join("tool.sh")).unwrap();
    w(root, "new.txt", "nuevo");
    w(root, "dir/x.bin", noise(20_000, 3));
    let c2 = commit(&mut r, "v2");
    w(root, "notes.md", "no versionado"); // untracked

    let st = r.checkout("v1", false).unwrap();
    assert_eq!((st.written, st.removed), (3, 1), "a.txt, tool.sh, x.bin restaurados; new.txt eliminado");
    assert_eq!(rd(root, "a.txt"), b"one");
    assert_eq!(rd(root, "dir/x.bin"), noise(20_000, 2));
    assert!(!root.join("new.txt").exists());
    assert_eq!(rd(root, "notes.md"), b"no versionado", "lo no versionado jamás se borra");
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; assert_eq!(fs::metadata(root.join("tool.sh")).unwrap().permissions().mode() & 0o777, 0o755); }
    assert_eq!(r.head().unwrap(), Head::Detached(c1));
    assert_eq!(kinds(&r.status().unwrap()), ["A:notes.md"]);

    r.checkout("main", false).unwrap();
    assert_eq!(r.head().unwrap(), Head::Branch { name: "main".into(), commit: Some(c2) });
    assert_eq!((rd(root, "a.txt"), rd(root, "new.txt")), (b"two".to_vec(), b"nuevo".to_vec()));
    assert!(!root.join("tool.sh").exists());

    // cambios sin confirmar bloquean el checkout; force los pisa
    w(root, "a.txt", "sin commit");
    match r.checkout("v1", false) { Err(RepoError::Dirty(p)) => assert_eq!(p, ["a.txt"]), o => panic!("{o:?}") }
    assert_eq!(rd(root, "a.txt"), b"sin commit", "un checkout rechazado no toca nada");
    r.checkout("v1", true).unwrap();
    assert_eq!(rd(root, "a.txt"), b"one");
    // un archivo nuevo que sería sobrescrito también bloquea
    r.checkout("main", false).unwrap();
    fs::remove_file(root.join("a.txt")).unwrap();
    r.commit("sin a", CommitOptions { code_ref: CodeRef::None, ..Default::default() }).unwrap();
    w(root, "a.txt", "otro contenido");
    r.create_branch("old", Some(&c1.to_hex())).unwrap();
    assert!(matches!(r.checkout("old", false), Err(RepoError::Dirty(p)) if p == ["a.txt"]));
}

#[test]
fn branches_and_commits_on_detached_head() {
    let (d, mut r) = project();
    w(d.path(), "f", "1");
    let c1 = commit(&mut r, "c1");
    assert_eq!(r.create_branch("feat/x", None).unwrap(), c1);
    assert!(matches!(r.create_branch("feat/x", None), Err(RepoError::BranchExists(_))));
    for bad in ["", "../x", "a b", &c1.to_hex()] { assert!(r.create_branch(bad, None).is_err(), "{bad:?}"); }
    r.checkout("feat/x", false).unwrap();
    w(d.path(), "f", "2");
    let c2 = commit(&mut r, "c2");
    let b = r.list_branches().unwrap();
    assert_eq!(b.iter().map(|x| (x.name.as_str(), x.commit, x.current)).collect::<Vec<_>>(), [("feat/x", c2, true), ("main", c1, false)]);
    assert!(matches!(r.delete_branch("feat/x"), Err(RepoError::CurrentBranch(_))));
    r.checkout("main", false).unwrap();
    r.delete_branch("feat/x").unwrap();
    assert!(matches!(r.delete_branch("feat/x"), Err(RepoError::BranchNotFound(_))));
    // commit en detached HEAD mueve HEAD, no ramas
    r.checkout(&c1.to_hex(), false).unwrap();
    w(d.path(), "f", "3");
    let c3 = commit(&mut r, "detached");
    assert_eq!((r.head().unwrap(), r.resolve("main").unwrap()), (Head::Detached(c3), c1));
    assert_eq!(r.list_tags().unwrap().len(), 0);
}

#[test]
fn autosave_shadow_ref() {
    let (d, mut r) = project();
    w(d.path(), "scene.json", "{\"v\":1}");
    let c1 = commit(&mut r, "c1");
    assert_eq!(r.autosave().unwrap(), None, "sin cambios no hay autosave");
    w(d.path(), "scene.json", "{\"v\":2}");
    let a1 = r.autosave().unwrap().unwrap();
    assert_eq!(r.autosave().unwrap(), None);
    w(d.path(), "scene.json", "{\"v\":3}");
    let a2 = r.autosave().unwrap().unwrap();
    assert_eq!(r.commit_info(&a2.to_hex()).unwrap().parents, vec![a1], "los autosaves se encadenan");
    assert_eq!(r.commit_info(&a1.to_hex()).unwrap().parents, vec![c1]);
    assert_eq!((r.resolve("main").unwrap(), r.log(10).unwrap().len()), (c1, 1), "la rama y su log no cambian");
    assert!(d.path().join(".avcs/refs/autosave/main").exists());
    let c2 = commit(&mut r, "c2 explícito");
    assert_eq!(r.commit_info("main").unwrap().parents, vec![c1], "el commit explícito cuelga de HEAD, no del autosave");
    assert!(!d.path().join(".avcs/refs/autosave/main").exists(), "el commit limpia el shadow-ref");
    assert_eq!(r.autosave().unwrap(), None);
    let _ = c2;
    assert!(r.poll_events().iter().any(|e| matches!(e, RepoEvent::AutosaveCreated { id } if *id == a1)));
}

#[test]
fn dedup_cold_tier_and_integrity() {
    let (d, mut r) = project();
    let asset = noise(2_000_000, 7);
    w(d.path(), "models/hero.glb", &asset);
    let logs: String = (0..40_000).map(|i| format!("evento {} ok\n", i % 313)).collect();
    w(d.path(), "log.txt", &logs);
    commit(&mut r, "c1");
    let before = r.store_stats().unwrap();
    let mut edited = asset.clone();
    edited[1_000_000..1_000_064].fill(0xAB);
    w(d.path(), "models/hero.glb", &edited);
    commit(&mut r, "edición local de 64 bytes");
    let after = r.store_stats().unwrap();
    assert!(after.objects - before.objects <= 12, "se añadieron {} objetos", after.objects - before.objects);
    assert!(after.stored_bytes - before.stored_bytes < 60_000, "se guardaron {} bytes nuevos para un cambio de 64", after.stored_bytes - before.stored_bytes);

    // densificación: el log (LZ4) pasa a Zstd; el contenido no cambia
    let dens = r.densify(&DensifyOptions { min_age: Duration::ZERO, budget_bytes: 1 << 30, max_time: Duration::from_secs(30) }).unwrap();
    assert!(dens.converted > 0 && dens.saved_bytes > 0, "{dens:?}");
    assert_eq!(r.read_file_at("HEAD", "log.txt").unwrap(), logs.as_bytes());
    assert_eq!(r.read_file_at("HEAD", "models/hero.glb").unwrap(), edited);
    assert!(r.fsck().unwrap().is_ok());

    // corrupción en disco: fsck la encuentra y la lectura falla (no devuelve datos malos)
    let blob_hash = r.store().list().unwrap().into_iter().find(|h| {
        let p = r.store().object_path(h);
        fs::metadata(&p).map(|m| m.len() > 5000 && m.len() < 9000).unwrap_or(false)
    }).expect("algún chunk de tamaño medio");
    let p = r.store().object_path(&blob_hash);
    let mut bytes = fs::read(&p).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    fs::write(&p, bytes).unwrap();
    assert!(r.fsck().unwrap().corrupt.contains(&blob_hash));
}

#[test]
fn gc_removes_only_unreachable() {
    let (d, mut r) = project();
    w(d.path(), "keep.bin", noise(30_000, 1));
    let c1 = commit(&mut r, "base");
    r.create_branch("tmp", None).unwrap();
    r.checkout("tmp", false).unwrap();
    w(d.path(), "tmp_only.bin", noise(50_000, 2));
    let c2 = commit(&mut r, "solo en tmp");
    r.checkout("main", false).unwrap();
    assert!(!d.path().join("tmp_only.bin").exists());

    let none = r.gc(Duration::from_secs(3600)).unwrap();
    assert_eq!(none.removed, 0, "dentro del periodo de gracia no se borra nada");
    r.delete_branch("tmp").unwrap();
    let st = r.gc(Duration::ZERO).unwrap();
    assert!(st.removed > 0 && st.freed_bytes > 0, "{st:?}");
    assert!(r.resolve(&c2.to_hex()).is_err(), "el commit huérfano desapareció");
    assert_eq!(r.resolve("main").unwrap(), c1);
    assert_eq!(r.read_file_at("main", "keep.bin").unwrap(), noise(30_000, 1));
    assert!(r.fsck().unwrap().is_ok());
    assert!(r.poll_events().iter().any(|e| matches!(e, RepoEvent::GcFinished { removed, .. } if *removed == st.removed)));
}

#[test]
fn repo_fs_exposes_history_through_the_vfs() {
    let (d, mut r) = project();
    w(d.path(), "src/a.txt", "v1");
    w(d.path(), "assets/tex/b.png", noise(9000, 4));
    r.commit("v1", CommitOptions { code_ref: CodeRef::None, ..Default::default() }).unwrap();
    r.tag("v1", None).unwrap();
    w(d.path(), "src/a.txt", "v2 más largo");
    commit(&mut r, "v2");

    let vfs = Vfs::new();
    vfs.mount("/history/v1", Arc::new(r.repo_fs("v1").unwrap())).unwrap();
    vfs.mount("/history/head", Arc::new(r.repo_fs("HEAD").unwrap())).unwrap();
    let p = |s: &str| VPath::parse(s).unwrap();
    assert_eq!(vfs.read(&p("/history/v1/src/a.txt")).unwrap(), b"v1");
    assert_eq!(vfs.read(&p("/history/head/src/a.txt")).unwrap(), "v2 más largo".as_bytes());
    assert_eq!(fs::read(d.path().join("src/a.txt")).unwrap(), "v2 más largo".as_bytes(), "el working tree real no se toca");
    assert_eq!(vfs.metadata(&p("/history/v1/assets")).unwrap().kind, NodeKind::Dir);
    assert_eq!(vfs.metadata(&p("/history/v1/assets/tex/b.png")).unwrap().size, 9000);
    let root: Vec<_> = vfs.read_dir(&p("/history/v1")).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(root, ["assets", "src"]);
    assert!(vfs.read(&p("/history/v1/src")).is_err() && vfs.read(&p("/history/v1/nope")).unwrap_err().is_not_found());
    assert!(!vfs.is_writable(), "la historia es de solo lectura");
    let idx = TreeIndex::build(&vfs, &p("/history/v1")).unwrap();
    assert_eq!((idx.len(), idx.find_by_ext("png").len()), (2, 1));
}

#[test]
fn records_git_code_ref() {
    let (d, mut r) = project();
    const OID: &str = "0123456789abcdef0123456789abcdef01234567";
    fs::create_dir_all(d.path().join(".git/refs/heads")).unwrap();
    fs::write(d.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(d.path().join(".git/refs/heads/main"), format!("{OID}\n")).unwrap();
    w(d.path(), "f", "1");
    r.commit("auto", CommitOptions::default()).unwrap();
    assert_eq!(r.commit_info("HEAD").unwrap().code_ref.as_deref(), Some(OID));
    w(d.path(), "f", "2");
    r.commit("sin ref", CommitOptions { code_ref: CodeRef::None, ..Default::default() }).unwrap();
    assert_eq!(r.commit_info("HEAD").unwrap().code_ref, None);
    w(d.path(), "f", "3");
    r.commit("explícito", CommitOptions { code_ref: CodeRef::Explicit("abc".into()), ..Default::default() }).unwrap();
    assert_eq!(r.commit_info("HEAD").unwrap().code_ref.as_deref(), Some("abc"));
    assert!(r.status().unwrap().is_empty(), ".git nunca se versiona");
}

#[test]
fn lock_blocks_concurrent_writers_and_steals_stale() {
    let (d, mut r) = project();
    w(d.path(), "f", "1");
    let lock = d.path().join(".avcs/lock");
    fs::write(&lock, std::process::id().to_string()).unwrap();
    assert!(matches!(r.commit("x", CommitOptions::default()), Err(RepoError::Locked(p)) if p == std::process::id()));
    #[cfg(target_os = "linux")]
    {
        fs::write(&lock, "4000000000").unwrap(); // pid inexistente: lock huérfano
        commit(&mut r, "robó el lock huérfano");
        assert!(!lock.exists(), "el lock se libera al terminar");
    }
}

#[test]
fn ignore_rules_and_symlinks() {
    let (d, mut r) = project();
    let root = d.path();
    w(root, ".avcsignore", "*.tmp\ncache/\n");
    w(root, "keep.txt", "x");
    w(root, "scratch.tmp", "x");
    w(root, "cache/blob", "x");
    w(root, "sub/cache/deep", "x");
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        w(outside.path(), "secret", "s");
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), root.join("flink")).unwrap();
        let (m, st) = r.snapshot().unwrap();
        assert_eq!(st.symlinks_skipped, 2);
        assert_eq!(m.files.keys().map(String::as_str).collect::<Vec<_>>(), [".avcsignore", "keep.txt"]);
    }
    assert_eq!(kinds(&r.status().unwrap()), ["A:.avcsignore", "A:keep.txt"]);
}

#[cfg(unix)]
#[test]
fn checkout_refuses_to_write_through_symlinks() {
    let (d, mut r) = project();
    let root = d.path();
    w(root, "d/x.txt", "dentro");
    let c1 = commit(&mut r, "c1");
    let outside = tempfile::tempdir().unwrap();
    fs::remove_dir_all(root.join("d")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("d")).unwrap();
    match r.checkout(&c1.to_hex(), true) { Err(RepoError::UnsafePath(_)) => {} o => panic!("{o:?}") }
    assert!(fs::read_dir(outside.path()).unwrap().next().is_none(), "no se escribió fuera del proyecto");
}

#[test]
fn persistence_and_init_errors() {
    let (d, mut r) = project();
    w(d.path(), "f", "1");
    let c1 = commit(&mut r, "c1");
    r.create_branch("b", None).unwrap();
    drop(r);
    let r2 = Repo::open(d.path()).unwrap();
    assert_eq!((r2.resolve("b").unwrap(), r2.author()), (c1, "klard"));
    assert_eq!(r2.head().unwrap(), Head::Branch { name: "main".into(), commit: Some(c1) });
    assert!(matches!(Repo::init(d.path()), Err(RepoError::AlreadyInitialized(_))));
    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(Repo::open(empty.path()), Err(RepoError::NotARepo(_))));
}
