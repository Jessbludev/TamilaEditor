#![cfg(feature = "vcs")]
use std::{ffi::{c_char, CString}, fs, ptr};
use tamila::*;

fn c(s: &str) -> CString { CString::new(s).unwrap() }
fn last_error() -> String {
    unsafe {
        let mut b = vec![0 as c_char; 512];
        tamila_last_error(b.as_mut_ptr(), b.len());
        std::ffi::CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned()
    }
}

#[test]
fn vcs_lifecycle_through_the_c_abi() {
    let d = tempfile::tempdir().unwrap();
    let dir = c(d.path().to_str().unwrap());
    unsafe {
        let mut r: *mut TamilaRepo = ptr::null_mut();
        assert_eq!(tamila_vcs_open(dir.as_ptr(), &mut r), TAMILA_ERR_NOT_FOUND, "aún no es un repo");
        assert!(r.is_null());
        assert_eq!(tamila_vcs_init(dir.as_ptr(), &mut r), TAMILA_OK);
        assert_eq!(tamila_vcs_init(dir.as_ptr(), &mut r.cast()), TAMILA_ERR_EXISTS);
        assert_eq!(tamila_vcs_set_author(r, c("klard").as_ptr()), TAMILA_OK);

        let (mut id, mut has) = ([0u8; 32], 9u8);
        assert_eq!(tamila_vcs_head(r, id.as_mut_ptr(), &mut has), TAMILA_OK);
        assert_eq!(has, 0, "rama sin commits");

        fs::write(d.path().join("scene.bin"), vec![7u8; 5000]).unwrap();
        let mut created = 9u8;
        assert_eq!(tamila_vcs_autosave(r, id.as_mut_ptr(), &mut created), TAMILA_OK);
        assert_eq!(created, 1);
        assert_eq!(tamila_vcs_autosave(r, id.as_mut_ptr(), &mut created), TAMILA_OK);
        assert_eq!(created, 0);

        assert_eq!(tamila_vcs_commit(r, c("c1").as_ptr(), id.as_mut_ptr()), TAMILA_OK);
        assert_ne!(id, [0u8; 32]);
        assert_eq!(tamila_vcs_head(r, [0u8; 32].as_mut_ptr(), &mut has), TAMILA_OK);
        assert_eq!(has, 1);
        assert_eq!(tamila_vcs_commit(r, c("c2").as_ptr(), ptr::null_mut()), TAMILA_ERR_NOTHING_TO_COMMIT);
        assert!(last_error().contains("nada que confirmar"));
        assert_eq!(tamila_vcs_commit(r, ptr::null(), ptr::null_mut()), TAMILA_ERR_NULL_ARG);
        assert_eq!(tamila_vcs_commit(ptr::null(), c("x").as_ptr(), ptr::null_mut()), TAMILA_ERR_NULL_ARG);

        // ramas
        assert_eq!(tamila_vcs_create_branch(r, c("feat").as_ptr(), ptr::null()), TAMILA_OK);
        assert_eq!(tamila_vcs_create_branch(r, c("feat").as_ptr(), ptr::null()), TAMILA_ERR_EXISTS);
        assert_eq!(tamila_vcs_delete_branch(r, c("feat").as_ptr()), TAMILA_OK);
        assert_eq!(tamila_vcs_delete_branch(r, c("main").as_ptr()), TAMILA_ERR_INVALID, "rama actual");

        // lectura + status con cambio
        let mut buf = TamilaBuffer { ptr: ptr::null_mut(), len: 0 };
        assert_eq!(tamila_vcs_read_file(r, c("HEAD").as_ptr(), c("scene.bin").as_ptr(), &mut buf), TAMILA_OK);
        assert_eq!(std::slice::from_raw_parts(buf.ptr, buf.len), vec![7u8; 5000].as_slice());
        tamila_buffer_free(buf);
        assert_eq!(tamila_vcs_read_file(r, c("HEAD").as_ptr(), c("nope").as_ptr(), &mut buf), TAMILA_ERR_UNKNOWN_REV);
        fs::remove_file(d.path().join("scene.bin")).unwrap();
        let mut cl: *mut TamilaChangeList = ptr::null_mut();
        assert_eq!(tamila_vcs_status(r, &mut cl), TAMILA_OK);
        let mut ci = std::mem::MaybeUninit::<TamilaChangeInfo>::uninit();
        assert_eq!((tamila_vcs_change_list_len(cl), tamila_vcs_change_list_get(cl, 0, ci.as_mut_ptr())), (1, TAMILA_OK));
        assert_eq!(ci.assume_init().kind, 2, "borrado");
        tamila_vcs_change_list_free(cl);
        tamila_vcs_change_list_free(ptr::null_mut());

        // checkout sin cambios sucios y restauración
        assert_eq!(tamila_vcs_checkout(r, c("main").as_ptr(), 0, ptr::null_mut(), ptr::null_mut()), TAMILA_ERR_DIRTY);
        let (mut w, mut rm) = (0u64, 0u64);
        assert_eq!(tamila_vcs_checkout(r, c("main").as_ptr(), 1, &mut w, &mut rm), TAMILA_OK);
        assert_eq!((w, rm), (1, 0));
        assert!(d.path().join("scene.bin").exists());

        // eventos de a uno, en orden
        let mut kinds = Vec::new();
        let mut ev = std::mem::MaybeUninit::<TamilaVcsEvent>::uninit();
        while tamila_vcs_poll_event(r, ev.as_mut_ptr()) == 1 { kinds.push(ev.assume_init_ref().kind); }
        assert_eq!(kinds.first(), Some(&TAMILA_VCS_EVENT_AUTOSAVE_CREATED));
        assert!(kinds.contains(&TAMILA_VCS_EVENT_COMMIT_CREATED) && kinds.contains(&TAMILA_VCS_EVENT_CHECKED_OUT));

        let (mut removed, mut freed) = (0u64, 0u64);
        assert_eq!(tamila_vcs_gc(r, 0, &mut removed, &mut freed), TAMILA_OK);
        assert!(removed >= 1, "el commit de autosave quedó huérfano al confirmar");
        assert_eq!(tamila_vcs_fsck(r), TAMILA_OK);
        tamila_vcs_free(r);
        tamila_vcs_free(ptr::null_mut());
    }
}
