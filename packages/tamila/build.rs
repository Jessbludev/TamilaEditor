//! Genera `include/tamila.h` (C) a partir de la API `extern "C"` de `src/lib.rs`.
//! El header se versiona: Zig lo consume con `@cImport(@cInclude("tamila.h"))`.
use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = dir.join("include").join("tamila.h");
    let cfg = cbindgen::Config {
        language: cbindgen::Language::C,
        include_guard: Some("TAMILA_H".into()),
        sys_includes: vec!["stddef.h".into(), "stdint.h".into(), "stdbool.h".into()],
        no_includes: true,
        documentation: true,
        documentation_style: cbindgen::DocumentationStyle::Doxy,
        usize_is_size_t: true,
        header: Some("/* Generado por build.rs con cbindgen. NO EDITAR. */".into()),
        cpp_compat: true,
        ..Default::default()
    };
    match cbindgen::Builder::new().with_crate(&dir).with_config(cfg).generate() {
        Ok(b) => { b.write_to_file(out); }
        Err(e) => println!("cargo:warning=no se pudo generar include/tamila.h: {e}"),
    }
}
