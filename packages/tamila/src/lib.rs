//! C ABI estable de los paquetes nativos de Tamila Editor.
//!
//! Convenciones:
//! - Toda función fallible devuelve `int32_t`: `TAMILA_OK` (0) o un código `TAMILA_ERR_*`.
//!   El detalle del último error del hilo se obtiene con [`tamila_last_error`].
//! - Los punteros de entrada se validan (nulos → `TAMILA_ERR_NULL_ARG`); los pánicos de Rust se
//!   capturan y se convierten en `TAMILA_ERR_PANIC`: nunca cruzan la frontera.
//! - Propiedad: lo que devuelve una función `*_open`/`*_new` lo libera la función `*_free` hermana;
//!   los búferes de [`tamila_pack_read`] se liberan con [`tamila_buffer_free`].
//! - Los hilos pueden compartir un `TamilaPack` (las lecturas se serializan internamente);
//!   `TamilaHasher` no es seguro para uso concurrente.
use std::{
    cell::RefCell,
    ffi::{c_char, CStr},
    fs::File,
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    slice,
};
use tamila_unpack::Pack;

pub const TAMILA_OK: i32 = 0;
pub const TAMILA_ERR_NULL_ARG: i32 = 1;
pub const TAMILA_ERR_INVALID_UTF8: i32 = 2;
pub const TAMILA_ERR_NOT_FOUND: i32 = 3;
pub const TAMILA_ERR_IO: i32 = 4;
pub const TAMILA_ERR_FORMAT: i32 = 5;
pub const TAMILA_ERR_INTEGRITY: i32 = 6;
pub const TAMILA_ERR_INVALID: i32 = 7;
pub const TAMILA_ERR_SIGNATURE: i32 = 8;
pub const TAMILA_ERR_OUT_OF_RANGE: i32 = 9;
pub const TAMILA_ERR_NOTHING_TO_COMMIT: i32 = 10;
pub const TAMILA_ERR_DIRTY: i32 = 11;
pub const TAMILA_ERR_LOCKED: i32 = 12;
pub const TAMILA_ERR_UNKNOWN_REV: i32 = 13;
pub const TAMILA_ERR_EXISTS: i32 = 14;
pub const TAMILA_ERR_PANIC: i32 = 99;

pub const TAMILA_HASH_LEN: usize = 32;
pub const TAMILA_PUBKEY_LEN: usize = 32;
pub const TAMILA_SIG_LEN: usize = 64;

#[cfg(feature = "vcs")]
mod vcs;
#[cfg(feature = "vcs")]
pub use vcs::*;

thread_local! { static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) }; }

type Fail = (i32, String);

fn fail<T>(code: i32, msg: impl Into<String>) -> Result<T, Fail> { Err((code, msg.into())) }

fn run(f: impl FnOnce() -> Result<(), Fail>) -> i32 {
    let (code, msg) = match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => return TAMILA_OK,
        Ok(Err(e)) => e,
        Err(_) => (TAMILA_ERR_PANIC, "panic interno de Rust".to_string()),
    };
    LAST_ERROR.with(|l| *l.borrow_mut() = msg);
    code
}

unsafe fn bytes<'a>(p: *const u8, len: usize) -> Result<&'a [u8], Fail> {
    if len == 0 { return Ok(&[]); }
    if p.is_null() { return fail(TAMILA_ERR_NULL_ARG, "puntero de datos nulo con longitud > 0"); }
    Ok(unsafe { slice::from_raw_parts(p, len) })
}
unsafe fn cstr<'a>(p: *const c_char, what: &str) -> Result<&'a str, Fail> {
    if p.is_null() { return fail(TAMILA_ERR_NULL_ARG, format!("{what} es nulo")); }
    unsafe { CStr::from_ptr(p) }.to_str().or_else(|_| fail(TAMILA_ERR_INVALID_UTF8, format!("{what} no es UTF-8")))
}
unsafe fn array<'a, const N: usize>(p: *const u8, what: &str) -> Result<&'a [u8; N], Fail> {
    if p.is_null() { return fail(TAMILA_ERR_NULL_ARG, format!("{what} es nulo")); }
    Ok(unsafe { &*(p as *const [u8; N]) })
}

/// Versión de la biblioteca (cadena estática terminada en NUL; no liberar).
#[unsafe(no_mangle)]
pub extern "C" fn tamila_version() -> *const c_char { concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char }

/// Copia el mensaje del último error de este hilo en `buf` (terminado en NUL, truncado a `cap`).
/// Devuelve la longitud completa del mensaje (sin NUL); con `buf == NULL` solo devuelve la longitud.
///
/// # Safety
/// `buf` debe ser nulo o apuntar a `cap` bytes escribibles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_last_error(buf: *mut c_char, cap: usize) -> usize {
    LAST_ERROR.with(|l| {
        let m = l.borrow();
        if !buf.is_null() && cap > 0 {
            let n = m.len().min(cap - 1);
            unsafe {
                std::ptr::copy_nonoverlapping(m.as_ptr(), buf as *mut u8, n);
                *buf.add(n) = 0;
            }
        }
        m.len()
    })
}

// ------------------------------------------------------------------ BLAKE3

/// BLAKE3 de `data[0..len]` en `out[0..32]`.
///
/// # Safety
/// `data` válido para `len` bytes (o nulo si `len == 0`); `out` válido para 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_b3_hash(data: *const u8, len: usize, out: *mut u8) -> i32 {
    run(|| {
        let d = unsafe { bytes(data, len)? };
        if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
        unsafe { std::ptr::copy_nonoverlapping(tamila_b3::hash(d).as_bytes().as_ptr(), out, TAMILA_HASH_LEN) };
        Ok(())
    })
}

/// Hasher BLAKE3 incremental (opaco).
pub struct TamilaHasher(tamila_b3::Hasher);

#[unsafe(no_mangle)]
pub extern "C" fn tamila_b3_hasher_new() -> *mut TamilaHasher { Box::into_raw(Box::new(TamilaHasher(tamila_b3::Hasher::new()))) }

/// # Safety
/// `h` debe ser un puntero devuelto por `tamila_b3_hasher_new` aún no liberado.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_b3_hasher_update(h: *mut TamilaHasher, data: *const u8, len: usize) -> i32 {
    run(|| {
        let h = unsafe { h.as_mut() }.ok_or((TAMILA_ERR_NULL_ARG, "hasher nulo".to_string()))?;
        h.0.update(unsafe { bytes(data, len)? });
        Ok(())
    })
}

/// Escribe el hash en `out[0..32]` sin consumir el hasher (se puede seguir actualizando).
///
/// # Safety
/// `h` válido; `out` válido para 32 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_b3_hasher_finalize(h: *const TamilaHasher, out: *mut u8) -> i32 {
    run(|| {
        let h = unsafe { h.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "hasher nulo".to_string()))?;
        if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
        unsafe { std::ptr::copy_nonoverlapping(h.0.finalize().as_bytes().as_ptr(), out, TAMILA_HASH_LEN) };
        Ok(())
    })
}

/// # Safety
/// `h` nulo o devuelto por `tamila_b3_hasher_new`; no usar tras liberar.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_b3_hasher_free(h: *mut TamilaHasher) { if !h.is_null() { drop(unsafe { Box::from_raw(h) }); } }

// ------------------------------------------------------------------ firmas

/// Verifica una firma ed25519 con separación de dominio (`context`, UTF-8 terminado en NUL).
/// Devuelve `TAMILA_OK` si es válida y `TAMILA_ERR_SIGNATURE` si no.
///
/// # Safety
/// `pubkey` 32 bytes, `sig` 64 bytes, `context` cadena C, `msg` válido para `msg_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_sign_verify(pubkey: *const u8, context: *const c_char, msg: *const u8, msg_len: usize, sig: *const u8) -> i32 {
    run(|| {
        let pk: &[u8; 32] = unsafe { array(pubkey, "pubkey")? };
        let sg: &[u8; 64] = unsafe { array(sig, "sig")? };
        let ctx = unsafe { cstr(context, "context")? };
        let m = unsafe { bytes(msg, msg_len)? };
        let pk = tamila_sign::PublicKey::from_bytes(*pk).or_else(|e| fail(TAMILA_ERR_SIGNATURE, e.to_string()))?;
        pk.verify(ctx, m, &tamila_sign::Signature::from_bytes(*sg)).or_else(|e| fail(TAMILA_ERR_SIGNATURE, e.to_string()))
    })
}

// ------------------------------------------------------------------ packs

/// Pack `.tpk` abierto (opaco).
pub struct TamilaPack(Pack<File>);

/// Búfer devuelto al llamador; liberar con `tamila_buffer_free`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TamilaBuffer {
    pub ptr: *mut u8,
    pub len: usize,
}

/// Información de una entrada del índice. `path_ptr` NO está terminado en NUL y vive mientras el pack esté abierto.
#[repr(C)]
pub struct TamilaEntryInfo {
    pub path_ptr: *const u8,
    pub path_len: usize,
    pub size: u64,
    /// 1 si es directorio.
    pub is_dir: u8,
}

fn map_unpack(e: tamila_unpack::UnpackError) -> Fail {
    use tamila_unpack::UnpackError as U;
    let code = match &e {
        U::NotFound(_) | U::NotAFile(_) => TAMILA_ERR_NOT_FOUND,
        U::Io(_) | U::Exists(_) => TAMILA_ERR_IO,
        U::Format(_) => TAMILA_ERR_FORMAT,
        U::Integrity(_) | U::Compressor(_) => TAMILA_ERR_INTEGRITY,
        U::UnsafePath(_) => TAMILA_ERR_INVALID,
    };
    (code, e.to_string())
}

/// Abre un pack, validando header, footer, hash del índice y estructura del índice.
///
/// # Safety
/// `path` cadena C UTF-8; `out` apunta a un `TamilaPack*` escribible. En error `*out` queda en NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_open(path: *const c_char, out: *mut *mut TamilaPack) -> i32 {
    run(|| {
        if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
        unsafe { *out = std::ptr::null_mut() };
        let p = unsafe { cstr(path, "path")? };
        let pack = Pack::open_path(Path::new(p)).map_err(map_unpack)?;
        unsafe { *out = Box::into_raw(Box::new(TamilaPack(pack))) };
        Ok(())
    })
}

/// # Safety
/// `p` nulo o devuelto por `tamila_pack_open`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_free(p: *mut TamilaPack) { if !p.is_null() { drop(unsafe { Box::from_raw(p) }); } }

/// Número de entradas (archivos + directorios); 0 si `p` es nulo.
///
/// # Safety
/// `p` nulo o válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_entry_count(p: *const TamilaPack) -> usize { unsafe { p.as_ref() }.map_or(0, |p| p.0.index().entries.len()) }

/// Entrada `idx` (0-based, ordenadas por ruta).
///
/// # Safety
/// `p` válido; `out` escribible.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_entry_info(p: *const TamilaPack, idx: usize, out: *mut TamilaEntryInfo) -> i32 {
    run(|| {
        let p = unsafe { p.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "pack nulo".to_string()))?;
        if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
        let e = p.0.index().entries.get(idx).ok_or((TAMILA_ERR_OUT_OF_RANGE, format!("índice {idx} fuera de rango")))?;
        unsafe {
            *out = TamilaEntryInfo { path_ptr: e.path.as_ptr(), path_len: e.path.len(), size: e.size, is_dir: (e.kind == tamila_format::EntryKind::Dir) as u8 };
        }
        Ok(())
    })
}

/// Lee un archivo completo (verificando hashes de chunks y de contenido).
///
/// # Safety
/// `p` válido, `path` cadena C, `out` escribible. En éxito, liberar `*out` con `tamila_buffer_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_read(p: *const TamilaPack, path: *const c_char, out: *mut TamilaBuffer) -> i32 {
    run(|| {
        let p = unsafe { p.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "pack nulo".to_string()))?;
        if out.is_null() { return fail(TAMILA_ERR_NULL_ARG, "out es nulo"); }
        unsafe { *out = TamilaBuffer { ptr: std::ptr::null_mut(), len: 0 } };
        let data = p.0.read_file(unsafe { cstr(path, "path")? }).map_err(map_unpack)?.into_boxed_slice();
        let len = data.len();
        unsafe { *out = TamilaBuffer { ptr: Box::into_raw(data) as *mut u8, len } };
        Ok(())
    })
}

/// # Safety
/// `buf` debe provenir de `tamila_pack_read` y no haberse liberado antes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_buffer_free(buf: TamilaBuffer) {
    if !buf.ptr.is_null() { drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(buf.ptr, buf.len)) }); }
}

/// Verifica todo el pack. `TAMILA_OK` si es íntegro; si no, `TAMILA_ERR_INTEGRITY` con el primer problema en `tamila_last_error`.
///
/// # Safety
/// `p` válido.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_verify(p: *const TamilaPack) -> i32 {
    run(|| {
        let p = unsafe { p.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "pack nulo".to_string()))?;
        let rep = p.0.verify().map_err(map_unpack)?;
        match rep.problems.first() {
            None => Ok(()),
            Some(pr) => fail(TAMILA_ERR_INTEGRITY, format!("{} problema(s); primero en {:?}: {}", rep.problems.len(), pr.path, pr.what)),
        }
    })
}

/// Extrae todo el pack bajo `dest` (rechaza rutas inseguras y symlinks). `overwrite != 0` reemplaza archivos existentes.
///
/// # Safety
/// `p` válido; `dest` cadena C.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_pack_extract(p: *const TamilaPack, dest: *const c_char, overwrite: u8) -> i32 {
    run(|| {
        let p = unsafe { p.as_ref() }.ok_or((TAMILA_ERR_NULL_ARG, "pack nulo".to_string()))?;
        p.0.extract_all(Path::new(unsafe { cstr(dest, "dest")? }), overwrite != 0).map(|_| ()).map_err(map_unpack)
    })
}

// ------------------------------------------------------------------ manifiestos

/// Valida un `manifest.toml` (esquema + reglas de seguridad). El motivo del rechazo queda en `tamila_last_error`.
///
/// # Safety
/// `toml` válido para `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tamila_manifest_validate(toml: *const u8, len: usize) -> i32 {
    run(|| {
        let b = unsafe { bytes(toml, len)? };
        let s = std::str::from_utf8(b).or_else(|_| fail(TAMILA_ERR_INVALID_UTF8, "el manifiesto no es UTF-8"))?;
        tamila_manifest::Manifest::parse(s).map(|_| ()).or_else(|e| fail(TAMILA_ERR_INVALID, e.to_string()))
    })
}
