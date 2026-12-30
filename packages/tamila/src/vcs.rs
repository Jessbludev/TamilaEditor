//! C ABI del VCS (feature `vcs`). Un `TamilaRepo` es seguro de compartir entre hilos: cada llamada toma un
//! mutex interno. Las listas (`TamilaChangeList`, `TamilaLogList`) son instantáneas inmutables y se liberan
//! con su `*_free`; los punteros de texto que entregan viven mientras la lista exista.
use super::{
    cstr, fail, run, Fail, TamilaBuffer, TAMILA_ERR_DIRTY, TAMILA_ERR_EXISTS, TAMILA_ERR_FORMAT, TAMILA_ERR_INTEGRITY, TAMILA_ERR_INVALID,
    TAMILA_ERR_IO, TAMILA_ERR_LOCKED, TAMILA_ERR_NOT_FOUND, TAMILA_ERR_NOTHING_TO_COMMIT, TAMILA_ERR_NULL_ARG, TAMILA_ERR_OUT_OF_RANGE, TAMILA_ERR_UNKNOWN_REV,
};
use std::{ffi::c_char, sync::{Mutex, MutexGuard}, time::Duration};
use tamila_vcs_core::{Change, Commit, Hash};
use tamila_vcs_repo::{CodeRef, CommitOptions, Repo, RepoError, RepoEvent};

/// Repositorio abierto (opaco).
pub struct TamilaRepo(Mutex<Repo>);
/// Instantánea de cambios (opaca).
pub struct TamilaChangeList(Vec<Change>);
/// Instantánea de historial (opaca).
pub struct TamilaLogList(Vec<(Hash, Commit)>);

fn map_err(e: RepoError) -> Fail {
    let code = match &e {
        RepoError::NothingToCommit => TAMILA_ERR_NOTHING_TO_COMMIT,
        RepoError::Dirty(_) => TAMILA_ERR_DIRTY,
        RepoError::Locked(_) => TAMILA_ERR_LOCKED,
        RepoError::UnknownRevision(_) | RepoError::Unborn => TAMILA_ERR_UNKNOWN_REV,
        RepoError::BranchExists(_) | RepoError::TagExists(_) | RepoError::AlreadyInitialized(_) => TAMILA_ERR_EXISTS,
        RepoError::BranchNotFound(_) | RepoError::NotARepo(_) => TAMILA_ERR_NOT_FOUND,
        RepoError::Io(_) => TAMILA_ERR_IO,
        RepoError::Store(tamila_vcs_core::StoreError::Corrupt(_)) => TAMILA_ERR_INTEGRITY,
        RepoError::Store(_) | RepoError::Vcs(_) => TAMILA_ERR_FORMAT,
        _ => TAMILA_ERR_INVALID,
    };
    (code, e.to_string())
}

fn repo<'a>(p: *const TamilaRepo) -> Result<MutexGuard<'a, Repo>, Fail> {
    let r = unsafe { p.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "repo nulo".to_string()))?;
    Ok(r.0.lock().unwrap_or_else(|e| e.into_inner()))
}
fn write_id(out: *mut u8, h: &Hash) -> Result<(), Fail> {
    if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
    unsafe { std::ptr::copy_nonoverlapping(h.as_bytes().as_ptr(), out, 32) };
    Ok(())
}
fn out_ptr<T>(p: *mut T, what: &str) -> Result<*mut T, Fail> { if p.is_null() { fail(TAMILA_ERR_NULL_ARG, format!("{what} es nulo")) } else { Ok(p) } }

/// Crea un repositorio en `path` (el directorio debe existir).
///
/// # Safety
/// `path` cadena C UTF-8; `out` escribible. En error `*out` queda NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_init(path: *const c_char, out: *mut *mut TamilaRepo) -> i32 {
    run(|| {
        let out = out_ptr(out, "out")?;
        unsafe { *out = std::ptr::null_mut() };
        let r = Repo::init(unsafe { cstr(path, "path")? }).map_err(map_err)?;
        unsafe { *out = Box::into_raw(Box::new(TamilaRepo(Mutex::new(r)))) };
        Ok(())
    })
}

/// Abre un repositorio existente.
///
/// # Safety
/// Igual que `tamila_vcs_init`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_open(path: *const c_char, out: *mut *mut TamilaRepo) -> i32 {
    run(|| {
        let out = out_ptr(out, "out")?;
        unsafe { *out = std::ptr::null_mut() };
        let r = Repo::open(unsafe { cstr(path, "path")? }).map_err(map_err)?;
        unsafe { *out = Box::into_raw(Box::new(TamilaRepo(Mutex::new(r)))) };
        Ok(())
    })
}

/// # Safety
/// `r` nulo o devuelto por `tamila_vcs_init/open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_free(r: *mut TamilaRepo) { if !r.is_null() { drop(unsafe { Box::from_raw(r) }); } }

/// # Safety
/// `r` válido; `author` cadena C.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_set_author(r: *const TamilaRepo, author: *const c_char) -> i32 {
    run(|| { let a = unsafe { cstr(author, "author")? }; repo(r)?.set_author(a).map_err(map_err) })
}

/// Confirma el estado actual. `out_id` recibe los 32 bytes del commit. `TAMILA_ERR_NOTHING_TO_COMMIT` si no hay cambios.
///
/// # Safety
/// `r` válido; `message` cadena C; `out_id` válido para 32 bytes (puede ser NULL si no interesa).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_commit(r: *const TamilaRepo, message: *const c_char, out_id: *mut u8) -> i32 {
    run(|| {
        let msg = unsafe { cstr(message, "message")? };
        let id = repo(r)?.commit(msg, CommitOptions { code_ref: CodeRef::Auto, allow_empty: false }).map_err(map_err)?;
        if !out_id.is_null() { write_id(out_id, &id)?; }
        Ok(())
    })
}

/// Autosave en el shadow-ref. `*created` = 1 si se creó un commit de autosave (y `out_id` lo recibe), 0 si no había cambios.
///
/// # Safety
/// `r` válido; `out_id` 32 bytes o NULL; `created` escribible o NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_autosave(r: *const TamilaRepo, out_id: *mut u8, created: *mut u8) -> i32 {
    run(|| {
        let id = repo(r)?.autosave().map_err(map_err)?;
        if !created.is_null() { unsafe { *created = id.is_some() as u8 }; }
        if let (Some(id), false) = (id, out_id.is_null()) { write_id(out_id, &id)?; }
        Ok(())
    })
}

/// Commit de HEAD. `*has_commit` = 0 en una rama sin commits.
///
/// # Safety
/// `r` válido; `out_id` 32 bytes; `has_commit` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_head(r: *const TamilaRepo, out_id: *mut u8, has_commit: *mut u8) -> i32 {
    run(|| {
        let h = repo(r)?.head_commit().map_err(map_err)?;
        if !has_commit.is_null() { unsafe { *has_commit = h.is_some() as u8 }; }
        if let Some(h) = h { write_id(out_id, &h)?; }
        Ok(())
    })
}

/// Materializa `rev` (HEAD, rama, tag o hash). `written`/`removed` pueden ser NULL.
///
/// # Safety
/// `r` válido; `rev` cadena C; contadores escribibles o NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_checkout(r: *const TamilaRepo, rev: *const c_char, force: u8, written: *mut u64, removed: *mut u64) -> i32 {
    run(|| {
        let rev = unsafe { cstr(rev, "rev")? };
        let st = repo(r)?.checkout(rev, force != 0).map_err(map_err)?;
        unsafe {
            if !written.is_null() { *written = st.written; }
            if !removed.is_null() { *removed = st.removed; }
        }
        Ok(())
    })
}

/// # Safety
/// `r` válido; `name` cadena C; `at` cadena C o NULL (= HEAD).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_create_branch(r: *const TamilaRepo, name: *const c_char, at: *const c_char) -> i32 {
    run(|| {
        let name = unsafe { cstr(name, "name")? };
        let at = if at.is_null() { None } else { Some(unsafe { cstr(at, "at")? }) };
        repo(r)?.create_branch(name, at).map(|_| ()).map_err(map_err)
    })
}

/// # Safety
/// `r` válido; `name` cadena C.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_delete_branch(r: *const TamilaRepo, name: *const c_char) -> i32 {
    run(|| { let n = unsafe { cstr(name, "name")? }; repo(r)?.delete_branch(n).map_err(map_err) })
}

/// # Safety
/// `r` válido; `name` cadena C; `at` cadena C o NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_tag(r: *const TamilaRepo, name: *const c_char, at: *const c_char) -> i32 {
    run(|| {
        let name = unsafe { cstr(name, "name")? };
        let at = if at.is_null() { None } else { Some(unsafe { cstr(at, "at")? }) };
        repo(r)?.tag(name, at).map(|_| ()).map_err(map_err)
    })
}

/// Lee un archivo en una revisión. Liberar con `tamila_buffer_free`.
///
/// # Safety
/// `r` válido; `rev` y `path` cadenas C; `out` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_read_file(r: *const TamilaRepo, rev: *const c_char, path: *const c_char, out: *mut TamilaBuffer) -> i32 {
    run(|| {
        let out = out_ptr(out, "out")?;
        unsafe { *out = TamilaBuffer { ptr: std::ptr::null_mut(), len: 0 } };
        let data = repo(r)?.read_file_at(unsafe { cstr(rev, "rev")? }, unsafe { cstr(path, "path")? }).map_err(map_err)?.into_boxed_slice();
        let len = data.len();
        unsafe { *out = TamilaBuffer { ptr: Box::into_raw(data) as *mut u8, len } };
        Ok(())
    })
}

// ---------------------------------------------------------------- status

/// Cambio del árbol de trabajo. `kind`: 0 = añadido, 1 = modificado, 2 = borrado. `path_ptr` sin NUL.
#[repr(C)]
pub struct TamilaChangeInfo {
    pub kind: u8,
    pub path_ptr: *const u8,
    pub path_len: usize,
}

/// Calcula el estado (cambios respecto a HEAD) como una lista inmutable.
///
/// # Safety
/// `r` válido; `out` escribible. Liberar con `tamila_vcs_change_list_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_status(r: *const TamilaRepo, out: *mut *mut TamilaChangeList) -> i32 {
    run(|| {
        let out = out_ptr(out, "out")?;
        unsafe { *out = std::ptr::null_mut() };
        let cs = repo(r)?.status().map_err(map_err)?;
        unsafe { *out = Box::into_raw(Box::new(TamilaChangeList(cs))) };
        Ok(())
    })
}

/// # Safety
/// `l` nulo o válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_change_list_len(l: *const TamilaChangeList) -> usize { unsafe { l.as_ref() }.map_or(0, |l| l.0.len()) }

/// # Safety
/// `l` válido; `out` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_change_list_get(l: *const TamilaChangeList, idx: usize, out: *mut TamilaChangeInfo) -> i32 {
    run(|| {
        let l = unsafe { l.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "lista nula".to_string()))?;
        let out = out_ptr(out, "out")?;
        let c = l.0.get(idx).ok_or((TAMILA_ERR_OUT_OF_RANGE, format!("índice {idx} fuera de rango")))?;
        let kind = match c { Change::Added { .. } => 0, Change::Modified { .. } => 1, Change::Deleted { .. } => 2 };
        unsafe { *out = TamilaChangeInfo { kind, path_ptr: c.path().as_ptr(), path_len: c.path().len() } };
        Ok(())
    })
}

/// # Safety
/// `l` nulo o devuelto por `tamila_vcs_status`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_change_list_free(l: *mut TamilaChangeList) { if !l.is_null() { drop(unsafe { Box::from_raw(l) }); } }

// ---------------------------------------------------------------- log

#[repr(C)]
pub struct TamilaLogEntry {
    pub id: [u8; 32],
    pub timestamp: u64,
    pub message_ptr: *const u8,
    pub message_len: usize,
    pub author_ptr: *const u8,
    pub author_len: usize,
    pub parent_count: usize,
}

/// Historial desde HEAD (hasta `limit` commits).
///
/// # Safety
/// `r` válido; `out` escribible. Liberar con `tamila_vcs_log_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_log(r: *const TamilaRepo, limit: usize, out: *mut *mut TamilaLogList) -> i32 {
    run(|| {
        let out = out_ptr(out, "out")?;
        unsafe { *out = std::ptr::null_mut() };
        let l = repo(r)?.log(limit).map_err(map_err)?;
        unsafe { *out = Box::into_raw(Box::new(TamilaLogList(l))) };
        Ok(())
    })
}

/// # Safety
/// `l` nulo o válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_log_len(l: *const TamilaLogList) -> usize { unsafe { l.as_ref() }.map_or(0, |l| l.0.len()) }

/// # Safety
/// `l` válido; `out` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_log_get(l: *const TamilaLogList, idx: usize, out: *mut TamilaLogEntry) -> i32 {
    run(|| {
        let l = unsafe { l.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "lista nula".to_string()))?;
        let out = out_ptr(out, "out")?;
        let (id, c) = l.0.get(idx).ok_or((TAMILA_ERR_OUT_OF_RANGE, format!("índice {idx} fuera de rango")))?;
        unsafe {
            *out = TamilaLogEntry {
                id: *id.as_bytes(), timestamp: c.timestamp, message_ptr: c.message.as_ptr(), message_len: c.message.len(),
                author_ptr: c.author.as_ptr(), author_len: c.author.len(), parent_count: c.parents.len(),
            };
        }
        Ok(())
    })
}

/// # Safety
/// `l` nulo o devuelto por `tamila_vcs_log`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_log_free(l: *mut TamilaLogList) { if !l.is_null() { drop(unsafe { Box::from_raw(l) }); } }

// ---------------------------------------------------------------- eventos (polling, sin callbacks)

pub const TAMILA_VCS_EVENT_COMMIT_CREATED: u8 = 1;
pub const TAMILA_VCS_EVENT_AUTOSAVE_CREATED: u8 = 2;
pub const TAMILA_VCS_EVENT_REF_MOVED: u8 = 3;
pub const TAMILA_VCS_EVENT_CHECKED_OUT: u8 = 4;
pub const TAMILA_VCS_EVENT_GC_FINISHED: u8 = 5;

#[repr(C)]
pub struct TamilaVcsEvent {
    pub kind: u8,
    /// Commit implicado (ceros si no aplica).
    pub id: [u8; 32],
    /// GC: objetos eliminados.
    pub value: u64,
}

/// Extrae el siguiente evento pendiente. Devuelve 1 si escribió uno en `out`, 0 si no hay más (o error).
/// Pensado para llamarse en el bucle del editor; no bloquea.
///
/// # Safety
/// `r` válido; `out` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_poll_event(r: *const TamilaRepo, out: *mut TamilaVcsEvent) -> i32 {
    let mut got = 0;
    let _ = run(|| {
        let out = out_ptr(out, "out")?;
        let mut g = repo(r)?;
        // un único evento por llamada: se re-encolan los demás en orden
        let mut evs = g.poll_events().into_iter();
        let Some(e) = evs.next() else { return Ok(()) };
        g.requeue_events(evs.collect());
        let zero = [0u8; 32];
        let ev = match e {
            RepoEvent::CommitCreated { id, .. } => TamilaVcsEvent { kind: TAMILA_VCS_EVENT_COMMIT_CREATED, id: *id.as_bytes(), value: 0 },
            RepoEvent::AutosaveCreated { id } => TamilaVcsEvent { kind: TAMILA_VCS_EVENT_AUTOSAVE_CREATED, id: *id.as_bytes(), value: 0 },
            RepoEvent::RefMoved { to, .. } => TamilaVcsEvent { kind: TAMILA_VCS_EVENT_REF_MOVED, id: to.map_or(zero, |h| *h.as_bytes()), value: 0 },
            RepoEvent::CheckedOut { target, .. } => TamilaVcsEvent { kind: TAMILA_VCS_EVENT_CHECKED_OUT, id: *target.as_bytes(), value: 0 },
            RepoEvent::GcFinished { removed, .. } => TamilaVcsEvent { kind: TAMILA_VCS_EVENT_GC_FINISHED, id: zero, value: removed },
        };
        unsafe { *out = ev };
        got = 1;
        Ok(())
    });
    got
}

// ---------------------------------------------------------------- mantenimiento

/// GC de objetos inalcanzables con periodo de gracia. `removed`/`freed_bytes` pueden ser NULL.
///
/// # Safety
/// `r` válido; contadores escribibles o NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_gc(r: *const TamilaRepo, grace_secs: u64, removed: *mut u64, freed_bytes: *mut u64) -> i32 {
    run(|| {
        let st = repo(r)?.gc(Duration::from_secs(grace_secs)).map_err(map_err)?;
        unsafe {
            if !removed.is_null() { *removed = st.removed; }
            if !freed_bytes.is_null() { *freed_bytes = st.freed_bytes; }
        }
        Ok(())
    })
}

/// Verificación de integridad. `TAMILA_OK` si todo está íntegro; si no, `TAMILA_ERR_INTEGRITY`.
///
/// # Safety
/// `r` válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_vcs_fsck(r: *const TamilaRepo) -> i32 {
    run(|| {
        let rep = repo(r)?.fsck().map_err(map_err)?;
        if rep.is_ok() { Ok(()) } else { fail(TAMILA_ERR_INTEGRITY, format!("{} faltantes, {} corruptos de {} objetos", rep.missing.len(), rep.corrupt.len(), rep.checked)) }
    })
}
