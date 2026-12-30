use crate::{
    git, ignore::IgnoreSet, lock::RepoLock, repofs::RepoFs,
    statcache::{now_ns, StatCache, StatEntry},
    worktree, RepoError, Result,
};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::{BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tamila_b3::Hash;
use tamila_compressor::Chunker;
use tamila_vcs_core::{
    diff, fsck as core_fsck, history, ingest, load_blob, load_commit, load_manifest, put_commit, put_manifest, read_blob, reachable,
    validate_ref_name, Change, Commit, FileEntry, FsckReport, Manifest, ObjectStore, RefStore,
};
use tamila_vcs_store::{DensifyOptions, DensifyStats, DiskStore, FileRefs, GcStats, StoreStats};

const MAX_EVENTS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    Branch { name: String, commit: Option<Hash> },
    Detached(Hash),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeRef { Auto, None, Explicit(String) }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitOptions {
    /// `Auto` lee el commit de Git del proyecto (sin invocar `git`).
    pub code_ref: CodeRef,
    pub allow_empty: bool,
}
impl Default for CommitOptions { fn default() -> Self { Self { code_ref: CodeRef::Auto, allow_empty: false } } }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnapshotStats { pub files: u64, pub reused: u64, pub ingested: u64, pub bytes_ingested: u64, pub symlinks_skipped: u64 }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckoutStats { pub written: u64, pub removed: u64 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchInfo { pub name: String, pub commit: Hash, pub current: bool }

/// Eventos como datos planos: el llamador los drena con [`Repo::poll_events`] (sin callbacks ni bus).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoEvent {
    CommitCreated { id: Hash, branch: Option<String> },
    AutosaveCreated { id: Hash },
    RefMoved { name: String, from: Option<Hash>, to: Option<Hash> },
    CheckedOut { target: Hash, branch: Option<String> },
    GcFinished { removed: u64, freed_bytes: u64 },
}

pub struct Repo {
    root: PathBuf,
    dir: PathBuf,
    store: Arc<DiskStore>,
    refs: FileRefs,
    chunker: Chunker,
    ignore: IgnoreSet,
    stat: StatCache,
    events: VecDeque<RepoEvent>,
    author: String,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
}

fn write_small(tmp_dir: &Path, dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    fs::create_dir_all(tmp_dir)?;
    let tmp = tmp_dir.join(format!("w-{}-{}", std::process::id(), now_ns()));
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(&tmp, dest).inspect_err(|_| { let _ = fs::remove_file(&tmp); })
}

fn branch_ref(name: &str) -> Result<String> {
    if name.is_empty() || Hash::from_hex(name).is_ok() { return Err(RepoError::InvalidArgument(format!("nombre de rama inválido: {name:?}"))); }
    let r = format!("heads/{name}");
    validate_ref_name(&r)?;
    Ok(r)
}

impl Repo {
    pub fn init(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let dir = root.join(".avcs");
        if dir.exists() { return Err(RepoError::AlreadyInitialized(root.display().to_string())); }
        fs::create_dir_all(&dir)?;
        write_small(&dir.join("tmp"), &dir.join("HEAD"), b"ref: heads/main\n")?;
        write_small(&dir.join("tmp"), &dir.join("config"), b"author=unknown\n")?;
        Self::open(root)
    }

    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let dir = root.join(".avcs");
        if !dir.join("HEAD").is_file() { return Err(RepoError::NotARepo(root.display().to_string())); }
        let author = fs::read_to_string(dir.join("config")).ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("author=").map(str::to_string))).unwrap_or_else(|| "unknown".into());
        Ok(Self {
            store: Arc::new(DiskStore::open(&dir)?),
            refs: FileRefs::open(dir.join("refs"), dir.join("tmp"))?,
            chunker: Chunker::default_cdc(),
            ignore: IgnoreSet::load(&root),
            stat: StatCache::load(&dir.join("statcache")),
            events: VecDeque::new(),
            author,
            clock: Box::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())),
            root,
            dir,
        })
    }

    pub fn root(&self) -> &Path { &self.root }
    pub fn store(&self) -> &Arc<DiskStore> { &self.store }
    pub fn set_chunker(&mut self, c: Chunker) { self.chunker = c; }
    pub fn set_clock(&mut self, f: impl Fn() -> u64 + Send + Sync + 'static) { self.clock = Box::new(f); }
    pub fn author(&self) -> &str { &self.author }
    pub fn set_author(&mut self, a: &str) -> Result<()> {
        if a.is_empty() || a.contains('\n') { return Err(RepoError::InvalidArgument("autor inválido".into())); }
        write_small(&self.dir.join("tmp"), &self.dir.join("config"), format!("author={a}\n").as_bytes())?;
        self.author = a.to_string();
        Ok(())
    }

    fn lock(&self) -> Result<RepoLock> { RepoLock::acquire(&self.dir.join("lock")) }
    fn emit(&mut self, e: RepoEvent) {
        if self.events.len() >= MAX_EVENTS { self.events.pop_front(); }
        self.events.push_back(e);
    }
    pub fn poll_events(&mut self) -> Vec<RepoEvent> { self.events.drain(..).collect() }
    /// Devuelve eventos al frente de la cola (para consumidores que extraen de a uno, como la C ABI).
    pub fn requeue_events(&mut self, evs: Vec<RepoEvent>) { for e in evs.into_iter().rev() { self.events.push_front(e); } self.events.truncate(MAX_EVENTS); }

    // ------------------------------------------------------------ HEAD y revisiones

    pub fn head(&self) -> Result<Head> {
        let s = fs::read_to_string(self.dir.join("HEAD"))?;
        let s = s.trim();
        if let Some(r) = s.strip_prefix("ref:") {
            let name = r.trim().strip_prefix("heads/").ok_or_else(|| RepoError::InvalidArgument("HEAD corrupto".into()))?.to_string();
            let commit = self.refs.get(&format!("heads/{name}"))?;
            Ok(Head::Branch { name, commit })
        } else {
            Hash::from_hex(s).map(Head::Detached).map_err(|_| RepoError::InvalidArgument("HEAD corrupto".into()))
        }
    }
    pub fn head_commit(&self) -> Result<Option<Hash>> { Ok(match self.head()? { Head::Branch { commit, .. } => commit, Head::Detached(h) => Some(h) }) }
    pub fn current_branch(&self) -> Result<Option<String>> { Ok(match self.head()? { Head::Branch { name, .. } => Some(name), Head::Detached(_) => None }) }

    /// `HEAD`, rama, tag o hash completo de un commit.
    pub fn resolve(&self, rev: &str) -> Result<Hash> {
        if rev == "HEAD" { return self.head_commit()?.ok_or(RepoError::Unborn); }
        for prefix in ["heads/", "tags/"] {
            let name = format!("{prefix}{rev}");
            if validate_ref_name(&name).is_ok() { if let Some(h) = self.refs.get(&name)? { return Ok(h); } }
        }
        if let Ok(h) = Hash::from_hex(rev) { if load_commit(&*self.store, &h).is_ok() { return Ok(h); } }
        Err(RepoError::UnknownRevision(rev.to_string()))
    }

    fn manifest_of(&self, commit: &Hash) -> Result<Manifest> { Ok(load_manifest(&*self.store, &load_commit(&*self.store, commit)?.manifest)?) }
    fn head_manifest(&self) -> Result<Manifest> { Ok(match self.head_commit()? { Some(c) => self.manifest_of(&c)?, None => Manifest::default() }) }
    fn write_head(&self, content: &str) -> Result<()> { Ok(write_small(&self.dir.join("tmp"), &self.dir.join("HEAD"), content.as_bytes())?) }

    // ------------------------------------------------------------ snapshot / status

    /// Escanea el working tree y guarda en el store todo contenido nuevo (chunks dedupeados). Archivos sin
    /// cambios (por la caché de stat) no se vuelven a leer. Las operaciones de lectura como `status` también
    /// ingieren: los objetos quedan protegidos por la gracia del GC y se reutilizan en el siguiente commit.
    pub fn snapshot(&mut self) -> Result<(Manifest, SnapshotStats)> {
        self.ignore = IgnoreSet::load(&self.root); // `.avcsignore` puede editarse en cualquier momento
        let (entries, links) = worktree::scan(&self.root, &self.ignore)?;
        let (mut m, mut st) = (Manifest::default(), SnapshotStats { symlinks_skipped: links, files: entries.len() as u64, ..Default::default() });
        for e in &entries {
            let cached = self.stat.lookup(&e.rel, e.size, e.mtime_ns, e.mode).filter(|b| self.store.contains(b).unwrap_or(false));
            let (blob, size) = match cached {
                Some(b) => { st.reused += 1; (b, e.size) }
                None => {
                    let (bh, blob) = ingest(&*self.store, BufReader::new(fs::File::open(&e.abs)?), &self.chunker)?;
                    st.ingested += 1;
                    st.bytes_ingested += blob.size;
                    if blob.size == e.size { self.stat.insert(&e.rel, StatEntry { size: e.size, mtime_ns: e.mtime_ns, mode: e.mode, blob: bh }); }
                    (bh, blob.size)
                }
            };
            m.files.insert(e.rel.clone(), FileEntry { blob, size, mode: e.mode });
        }
        if st.ingested > 0 { self.save_statcache(&entries.iter().map(|e| e.rel.as_str()).collect()); }
        Ok((m, st))
    }

    fn save_statcache(&mut self, keep: &HashSet<&str>) {
        self.stat.retain_paths(keep);
        let text = self.stat.serialize();
        let _ = write_small(&self.dir.join("tmp"), &self.dir.join("statcache"), text.as_bytes()); // es solo una caché
    }

    /// Cambios del working tree respecto al commit de HEAD.
    pub fn status(&mut self) -> Result<Vec<Change>> {
        let base = self.head_manifest()?;
        let (now, _) = self.snapshot()?;
        Ok(diff(&base, &now))
    }

    // ------------------------------------------------------------ commits

    pub fn commit(&mut self, message: &str, opts: CommitOptions) -> Result<Hash> {
        if message.trim().is_empty() { return Err(RepoError::InvalidArgument("mensaje vacío".into())); }
        let _l = self.lock()?;
        let (manifest, _) = self.snapshot()?;
        let head = self.head()?;
        let parent = match &head { Head::Branch { commit, .. } => *commit, Head::Detached(h) => Some(*h) };
        let unchanged = match parent { Some(p) => self.manifest_of(&p)? == manifest, None => manifest.files.is_empty() };
        if unchanged && !opts.allow_empty { return Err(RepoError::NothingToCommit); }
        let code_ref = match opts.code_ref { CodeRef::Auto => git::detect_git_head(&self.root), CodeRef::None => None, CodeRef::Explicit(s) => Some(s) };
        let mh = put_manifest(&*self.store, &manifest)?;
        let id = put_commit(&*self.store, &Commit { manifest: mh, parents: parent.into_iter().collect(), author: self.author.clone(), timestamp: (self.clock)(), message: message.to_string(), code_ref })?;
        match head {
            Head::Branch { name, commit } => {
                let r = format!("heads/{name}");
                if !self.refs.compare_and_set(&r, commit, Some(id))? { return Err(RepoError::RefMoved(r)); }
                self.emit(RepoEvent::RefMoved { name: r, from: commit, to: Some(id) });
                // un commit explícito reemplaza al shadow-ref de autosave de esa rama
                let ar = format!("autosave/{name}");
                if let Some(t) = self.refs.get(&ar)? { self.refs.compare_and_set(&ar, Some(t), None)?; }
                self.emit(RepoEvent::CommitCreated { id, branch: Some(name) });
            }
            Head::Detached(_) => { self.write_head(&format!("{}\n", id.to_hex()))?; self.emit(RepoEvent::CommitCreated { id, branch: None }); }
        }
        Ok(id)
    }

    /// Guarda el estado actual en `refs/autosave/<rama>` sin tocar la rama ni HEAD. Es barato (dedupe + caché de
    /// stat). `None` si no hay nada nuevo desde el último autosave/commit.
    pub fn autosave(&mut self) -> Result<Option<Hash>> {
        let _l = self.lock()?;
        let (manifest, _) = self.snapshot()?;
        let head = self.head()?;
        let (branch, head_commit) = match &head { Head::Branch { name, commit } => (name.clone(), *commit), Head::Detached(h) => ("detached".to_string(), Some(*h)) };
        let ar = format!("autosave/{branch}");
        let tip = self.refs.get(&ar)?;
        let base = tip.or(head_commit);
        let unchanged = match base { Some(b) => self.manifest_of(&b)? == manifest, None => manifest.files.is_empty() };
        if unchanged { return Ok(None); }
        let mh = put_manifest(&*self.store, &manifest)?;
        let id = put_commit(&*self.store, &Commit { manifest: mh, parents: base.into_iter().collect(), author: self.author.clone(), timestamp: (self.clock)(), message: "autosave".into(), code_ref: git::detect_git_head(&self.root) })?;
        if !self.refs.compare_and_set(&ar, tip, Some(id))? { return Err(RepoError::RefMoved(ar)); }
        self.emit(RepoEvent::AutosaveCreated { id });
        Ok(Some(id))
    }

    pub fn log(&self, limit: usize) -> Result<Vec<(Hash, Commit)>> {
        match self.head_commit()? { Some(h) => Ok(history(&*self.store, &h, limit)?), None => Ok(vec![]) }
    }
    pub fn log_of(&self, rev: &str, limit: usize) -> Result<Vec<(Hash, Commit)>> { Ok(history(&*self.store, &self.resolve(rev)?, limit)?) }
    pub fn commit_info(&self, rev: &str) -> Result<Commit> { Ok(load_commit(&*self.store, &self.resolve(rev)?)?) }

    pub fn diff(&self, a: &str, b: &str) -> Result<Vec<Change>> {
        Ok(diff(&self.manifest_of(&self.resolve(a)?)?, &self.manifest_of(&self.resolve(b)?)?))
    }

    pub fn read_file_at(&self, rev: &str, path: &str) -> Result<Vec<u8>> {
        let m = self.manifest_of(&self.resolve(rev)?)?;
        let e = m.files.get(path.trim_start_matches('/')).ok_or_else(|| RepoError::UnknownRevision(format!("{rev}:{path}")))?;
        let blob = load_blob(&*self.store, &e.blob)?;
        let mut out = Vec::with_capacity(blob.size.min(1 << 28) as usize);
        read_blob(&*self.store, &blob, &mut out)?;
        Ok(out)
    }

    /// Vista de solo lectura de un commit para montar en el VFS.
    pub fn repo_fs(&self, rev: &str) -> Result<RepoFs> {
        let store: Arc<dyn ObjectStore> = self.store.clone();
        Ok(RepoFs::new(store, self.manifest_of(&self.resolve(rev)?)?))
    }

    // ------------------------------------------------------------ ramas y tags

    pub fn create_branch(&mut self, name: &str, at: Option<&str>) -> Result<Hash> {
        let _l = self.lock()?;
        let r = branch_ref(name)?;
        let target = self.resolve(at.unwrap_or("HEAD"))?;
        if !self.refs.compare_and_set(&r, None, Some(target))? { return Err(RepoError::BranchExists(name.to_string())); }
        self.emit(RepoEvent::RefMoved { name: r, from: None, to: Some(target) });
        Ok(target)
    }

    pub fn delete_branch(&mut self, name: &str) -> Result<()> {
        let _l = self.lock()?;
        let r = branch_ref(name)?;
        if self.current_branch()?.as_deref() == Some(name) { return Err(RepoError::CurrentBranch(name.to_string())); }
        let Some(h) = self.refs.get(&r)? else { return Err(RepoError::BranchNotFound(name.to_string())) };
        if !self.refs.compare_and_set(&r, Some(h), None)? { return Err(RepoError::RefMoved(r)); }
        let ar = format!("autosave/{name}");
        if let Some(t) = self.refs.get(&ar)? { self.refs.compare_and_set(&ar, Some(t), None)?; }
        self.emit(RepoEvent::RefMoved { name: r, from: Some(h), to: None });
        Ok(())
    }

    pub fn list_branches(&self) -> Result<Vec<BranchInfo>> {
        let cur = self.current_branch()?;
        Ok(self.refs.list("heads/")?.into_iter().map(|(n, c)| { let name = n["heads/".len()..].to_string(); BranchInfo { current: cur.as_deref() == Some(&name), name, commit: c } }).collect())
    }

    pub fn tag(&mut self, name: &str, at: Option<&str>) -> Result<Hash> {
        let _l = self.lock()?;
        let r = format!("tags/{name}");
        validate_ref_name(&r)?;
        let target = self.resolve(at.unwrap_or("HEAD"))?;
        if !self.refs.compare_and_set(&r, None, Some(target))? { return Err(RepoError::TagExists(name.to_string())); }
        self.emit(RepoEvent::RefMoved { name: r, from: None, to: Some(target) });
        Ok(target)
    }
    pub fn list_tags(&self) -> Result<Vec<(String, Hash)>> { Ok(self.refs.list("tags/")?.into_iter().map(|(n, h)| (n["tags/".len()..].to_string(), h)).collect()) }

    // ------------------------------------------------------------ checkout

    /// Materializa `rev` en el working tree. Sin `force` se niega si hay cambios sin confirmar en archivos
    /// versionados (o archivos nuevos que serían sobrescritos). Los archivos no versionados nunca se borran.
    pub fn checkout(&mut self, rev: &str, force: bool) -> Result<CheckoutStats> {
        let _l = self.lock()?;
        let target = self.resolve(rev)?;
        let target_m = self.manifest_of(&target)?;
        let cur_m = self.head_manifest()?;
        let (now, _) = self.snapshot()?;

        if !force {
            let dirty: Vec<String> = diff(&cur_m, &now).into_iter().filter(|c| match c {
                Change::Modified { .. } | Change::Deleted { .. } => true,
                Change::Added { path, .. } => target_m.files.get(path).is_some_and(|t| now.files.get(path) != Some(t)),
            }).map(|c| c.path().to_string()).collect();
            if !dirty.is_empty() { return Err(RepoError::Dirty(dirty)); }
        }

        let mut stats = CheckoutStats::default();
        for path in cur_m.files.keys().filter(|p| !target_m.files.contains_key(*p)) {
            let dest = tamila_unpack::location::safe_join(&self.root, path).map_err(|e| RepoError::UnsafePath(e.to_string()))?;
            if fs::symlink_metadata(&dest).is_ok_and(|m| m.is_file()) {
                fs::remove_file(&dest)?;
                stats.removed += 1;
                let mut d = dest.parent();
                while let Some(p) = d.filter(|p| *p != self.root) { if fs::remove_dir(p).is_err() { break; } d = p.parent(); }
            }
        }
        for (path, e) in &target_m.files {
            if now.files.get(path) == Some(e) { continue; }
            self.materialize(path, e)?;
            stats.written += 1;
        }
        let keep: HashSet<&str> = target_m.files.keys().map(String::as_str).collect();
        self.save_statcache(&keep);

        let is_branch = branch_ref(rev).ok().map(|r| self.refs.get(&r)).transpose()?.flatten().is_some();
        let branch = if rev == "HEAD" { self.current_branch()? } else if is_branch { Some(rev.to_string()) } else { None };
        if rev != "HEAD" {
            match &branch { Some(b) => self.write_head(&format!("ref: heads/{b}\n"))?, None => self.write_head(&format!("{}\n", target.to_hex()))? }
        }
        self.emit(RepoEvent::CheckedOut { target, branch });
        Ok(stats)
    }

    fn materialize(&mut self, rel: &str, e: &FileEntry) -> Result<()> {
        let dest = tamila_unpack::location::safe_join(&self.root, rel).map_err(|err| RepoError::UnsafePath(err.to_string()))?;
        if let Some(parent) = dest.parent() { fs::create_dir_all(parent).map_err(|err| RepoError::UnsafePath(format!("{rel}: {err}")))?; }
        if let Ok(md) = fs::symlink_metadata(&dest) {
            if md.is_dir() { return Err(RepoError::UnsafePath(format!("{rel}: es un directorio en el árbol de trabajo"))); }
        }
        let blob = load_blob(&*self.store, &e.blob)?;
        let tmp = self.dir.join("tmp").join(format!("co-{}-{}", std::process::id(), now_ns()));
        let res = (|| -> Result<()> {
            let mut w = BufWriter::new(fs::File::create(&tmp)?);
            read_blob(&*self.store, &blob, &mut w)?;
            w.flush()?;
            let f = w.into_inner().map_err(|e| e.into_error())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                f.set_permissions(fs::Permissions::from_mode(e.mode & 0o777))?;
            }
            f.sync_all()?;
            Ok(fs::rename(&tmp, &dest)?)
        })();
        if res.is_err() { let _ = fs::remove_file(&tmp); }
        res?;
        if let Ok(md) = fs::metadata(&dest) {
            self.stat.insert(rel, StatEntry { size: md.len(), mtime_ns: worktree::mtime_ns(&md), mode: worktree::norm_mode(&md), blob: e.blob });
        }
        Ok(())
    }

    // ------------------------------------------------------------ mantenimiento

    fn all_roots(&self) -> Result<Vec<Hash>> {
        let mut roots: Vec<Hash> = self.refs.list("")?.into_iter().map(|(_, h)| h).collect();
        if let Head::Detached(h) = self.head()? { roots.push(h); }
        roots.sort();
        roots.dedup();
        Ok(roots)
    }

    /// Borra objetos inalcanzables más viejos que `grace`. Se consideran vivos: todas las refs (ramas, tags,
    /// autosave), HEAD y el contenido ya ingerido que la caché de stat referencia (trabajo aún sin commit).
    pub fn gc(&mut self, grace: Duration) -> Result<GcStats> {
        let _l = self.lock()?;
        let mut live = reachable(&*self.store, &self.all_roots()?)?;
        for (b, _) in self.stat_blobs() {
            if let Ok(blob) = load_blob(&*self.store, &b) { live.insert(b); live.extend(blob.chunks.iter().map(|c| c.hash)); }
        }
        let st = self.store.gc(&live, grace)?;
        self.emit(RepoEvent::GcFinished { removed: st.removed, freed_bytes: st.freed_bytes });
        Ok(st)
    }
    fn stat_blobs(&self) -> Vec<(Hash, ())> { self.stat.blobs().into_iter().map(|b| (b, ())).collect() }

    /// Integridad completa: grafo alcanzable desde todas las refs + verificación física de cada objeto.
    pub fn fsck(&self) -> Result<FsckReport> {
        let mut rep = core_fsck(&*self.store, &self.all_roots()?)?;
        for h in self.store.verify_all()? { if !rep.corrupt.contains(&h) { rep.corrupt.push(h); } }
        rep.corrupt.sort();
        Ok(rep)
    }

    /// Una pasada del worker de densificación (LZ4 → Zstd) con presupuesto.
    pub fn densify(&self, o: &DensifyOptions) -> Result<DensifyStats> { Ok(self.store.densify(o)?) }
    pub fn store_stats(&self) -> Result<StoreStats> { Ok(self.store.stats()?) }
}
