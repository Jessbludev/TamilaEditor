use std::ffi::{c_char, CString};
use std::ptr;
use tamila::*;
use tamila_compressor::{FileMeta, PackOptions, PackWriter};

fn last_error() -> String {
    unsafe {
        let n = tamila_last_error(ptr::null_mut(), 0);
        let mut b = vec![0 as c_char; n + 1];
        assert_eq!(tamila_last_error(b.as_mut_ptr(), b.len()), n);
        std::ffi::CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned()
    }
}
fn c(s: &str) -> CString { CString::new(s).unwrap() }

fn sample_pack(dir: &std::path::Path) -> std::path::PathBuf {
    let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
    w.add_bytes("hello.txt", FileMeta::FILE, b"hola tamila").unwrap();
    w.add_bytes("assets/big.bin", FileMeta::FILE, &vec![42u8; 300_000]).unwrap();
    let p = dir.join("sample.tpk");
    std::fs::write(&p, w.finish().unwrap().0).unwrap();
    p
}

#[test]
fn b3_oneshot_and_incremental() {
    unsafe {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        assert_eq!(tamila_b3_hash(b"abc".as_ptr(), 3, a.as_mut_ptr()), TAMILA_OK);
        assert_eq!(a, *tamila_b3::hash(b"abc").as_bytes());
        let h = tamila_b3_hasher_new();
        assert_eq!(tamila_b3_hasher_update(h, b"a".as_ptr(), 1), TAMILA_OK);
        assert_eq!(tamila_b3_hasher_update(h, b"bc".as_ptr(), 2), TAMILA_OK);
        assert_eq!(tamila_b3_hasher_update(h, ptr::null(), 0), TAMILA_OK, "len 0 con puntero nulo es válido");
        assert_eq!(tamila_b3_hasher_finalize(h, b.as_mut_ptr()), TAMILA_OK);
        assert_eq!(a, b);
        tamila_b3_hasher_free(h);
        tamila_b3_hasher_free(ptr::null_mut());
        // hash vacío
        assert_eq!(tamila_b3_hash(ptr::null(), 0, a.as_mut_ptr()), TAMILA_OK);
        assert_eq!(a, *tamila_b3::hash(b"").as_bytes());
        // argumentos inválidos
        assert_eq!(tamila_b3_hash(ptr::null(), 5, a.as_mut_ptr()), TAMILA_ERR_NULL_ARG);
        assert_eq!(tamila_b3_hash(b"x".as_ptr(), 1, ptr::null_mut()), TAMILA_ERR_NULL_ARG);
        assert_eq!(tamila_b3_hasher_update(ptr::null_mut(), b"x".as_ptr(), 1), TAMILA_ERR_NULL_ARG);
        assert!(last_error().contains("nulo"));
    }
}

#[test]
fn signature_verification() {
    let sk = tamila_sign::SigningKey::from_seed([9; 32]);
    let sig = sk.sign("ctx", b"mensaje");
    let pk = *sk.public().as_bytes();
    unsafe {
        assert_eq!(tamila_sign_verify(pk.as_ptr(), c("ctx").as_ptr(), b"mensaje".as_ptr(), 7, sig.as_bytes().as_ptr()), TAMILA_OK);
        assert_eq!(tamila_sign_verify(pk.as_ptr(), c("otro").as_ptr(), b"mensaje".as_ptr(), 7, sig.as_bytes().as_ptr()), TAMILA_ERR_SIGNATURE);
        assert_eq!(tamila_sign_verify(pk.as_ptr(), c("ctx").as_ptr(), b"mensajE".as_ptr(), 7, sig.as_bytes().as_ptr()), TAMILA_ERR_SIGNATURE);
        assert_eq!(tamila_sign_verify(ptr::null(), c("ctx").as_ptr(), b"m".as_ptr(), 1, sig.as_bytes().as_ptr()), TAMILA_ERR_NULL_ARG);
        assert_eq!(tamila_sign_verify(pk.as_ptr(), ptr::null(), b"m".as_ptr(), 1, sig.as_bytes().as_ptr()), TAMILA_ERR_NULL_ARG);
    }
}

#[test]
fn pack_lifecycle() {
    let d = tempfile::tempdir().unwrap();
    let path = c(sample_pack(d.path()).to_str().unwrap());
    unsafe {
        let mut p: *mut TamilaPack = ptr::null_mut();
        assert_eq!(tamila_pack_open(path.as_ptr(), &mut p), TAMILA_OK);
        assert!(!p.is_null());

        // recorrido del índice
        let n = tamila_pack_entry_count(p);
        assert_eq!(n, 3, "assets/, assets/big.bin, hello.txt");
        let mut seen = Vec::new();
        for i in 0..n {
            let mut e = std::mem::MaybeUninit::<TamilaEntryInfo>::uninit();
            assert_eq!(tamila_pack_entry_info(p, i, e.as_mut_ptr()), TAMILA_OK);
            let e = e.assume_init();
            seen.push((String::from_utf8(std::slice::from_raw_parts(e.path_ptr, e.path_len).to_vec()).unwrap(), e.size, e.is_dir));
        }
        assert_eq!(seen, [("assets".to_string(), 0, 1), ("assets/big.bin".to_string(), 300_000, 0), ("hello.txt".to_string(), 11, 0)]);
        let mut e = std::mem::MaybeUninit::<TamilaEntryInfo>::uninit();
        assert_eq!(tamila_pack_entry_info(p, 99, e.as_mut_ptr()), TAMILA_ERR_OUT_OF_RANGE);

        // lectura
        let mut buf = TamilaBuffer { ptr: ptr::null_mut(), len: 0 };
        assert_eq!(tamila_pack_read(p, c("hello.txt").as_ptr(), &mut buf), TAMILA_OK);
        assert_eq!(std::slice::from_raw_parts(buf.ptr, buf.len), b"hola tamila");
        tamila_buffer_free(buf);
        assert_eq!(tamila_pack_read(p, c("nope").as_ptr(), &mut buf), TAMILA_ERR_NOT_FOUND);
        assert!(buf.ptr.is_null() && buf.len == 0, "en error el búfer queda vacío");
        assert_ne!(tamila_pack_read(p, c("../x").as_ptr(), &mut buf), TAMILA_OK, "las rutas con .. se rechazan");
        tamila_buffer_free(TamilaBuffer { ptr: ptr::null_mut(), len: 0 });

        // verificación y extracción
        assert_eq!(tamila_pack_verify(p), TAMILA_OK);
        let out = tempfile::tempdir().unwrap();
        let dest = c(out.path().to_str().unwrap());
        assert_eq!(tamila_pack_extract(p, dest.as_ptr(), 0), TAMILA_OK);
        assert_eq!(std::fs::read(out.path().join("hello.txt")).unwrap(), b"hola tamila");
        assert_eq!(std::fs::metadata(out.path().join("assets/big.bin")).unwrap().len(), 300_000);
        assert_eq!(tamila_pack_extract(p, dest.as_ptr(), 0), TAMILA_ERR_IO, "no sobrescribe sin permiso");
        assert_eq!(tamila_pack_extract(p, dest.as_ptr(), 1), TAMILA_OK);

        tamila_pack_free(p);
        tamila_pack_free(ptr::null_mut());
        assert_eq!(tamila_pack_entry_count(ptr::null()), 0);
    }
}

#[test]
fn pack_open_errors_and_corruption() {
    let d = tempfile::tempdir().unwrap();
    unsafe {
        let mut p: *mut TamilaPack = 1 as *mut TamilaPack;
        assert_eq!(tamila_pack_open(c("/no/existe.tpk").as_ptr(), &mut p), TAMILA_ERR_IO);
        assert!(p.is_null(), "*out se pone a NULL en error");
        assert_eq!(tamila_pack_open(ptr::null(), &mut p), TAMILA_ERR_NULL_ARG);
        assert_eq!(tamila_pack_open(c("x").as_ptr(), ptr::null_mut()), TAMILA_ERR_NULL_ARG);
        let bad = [0xFFu8, 0xFE, 0];
        assert_eq!(tamila_pack_open(bad.as_ptr() as *const c_char, &mut p), TAMILA_ERR_INVALID_UTF8);

        let garbage = d.path().join("garbage.tpk");
        std::fs::write(&garbage, vec![7u8; 500]).unwrap();
        assert_ne!(tamila_pack_open(c(garbage.to_str().unwrap()).as_ptr(), &mut p), TAMILA_OK);
        assert!(p.is_null());
        assert!(!last_error().is_empty());

        // datos alterados: abre (índice intacto) pero verify falla
        let good = sample_pack(d.path());
        let mut bytes = std::fs::read(&good).unwrap();
        bytes[10] ^= 0xFF; // dentro del primer chunk (hello.txt), el índice sigue intacto
        let tampered = d.path().join("tampered.tpk");
        std::fs::write(&tampered, bytes).unwrap();
        assert_eq!(tamila_pack_open(c(tampered.to_str().unwrap()).as_ptr(), &mut p), TAMILA_OK);
        assert_eq!(tamila_pack_verify(p), TAMILA_ERR_INTEGRITY);
        assert!(last_error().contains("problema"));
        tamila_pack_free(p);
    }
}

#[test]
fn manifest_validation_and_version() {
    let ok = b"id=\"acme.t\"\nname=\"T\"\nversion=\"1.0.0\"\nkind=\"plugin\"\nentry=\"p.wasm\"\n";
    unsafe {
        assert_eq!(tamila_manifest_validate(ok.as_ptr(), ok.len()), TAMILA_OK);
        let bad = b"id = \"x\"";
        assert_eq!(tamila_manifest_validate(bad.as_ptr(), bad.len()), TAMILA_ERR_INVALID);
        assert!(!last_error().is_empty());
        assert_eq!(tamila_manifest_validate([0xFFu8].as_ptr(), 1), TAMILA_ERR_INVALID_UTF8);
        assert_eq!(tamila_manifest_validate(ptr::null(), 3), TAMILA_ERR_NULL_ARG);
        assert_eq!(std::ffi::CStr::from_ptr(tamila_version()).to_str().unwrap(), env!("CARGO_PKG_VERSION"));
        // truncado del mensaje de error
        let mut small = [0 as c_char; 4];
        let full = tamila_last_error(small.as_mut_ptr(), small.len());
        assert!(full > 3);
        assert_eq!(small[3], 0, "siempre terminado en NUL");
    }
}
