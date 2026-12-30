//! Compila `tests/c/smoke.c` con gcc/cc contra el header generado y enlaza la biblioteca estática.
use std::{path::PathBuf, process::Command};
use tamila_compressor::{FileMeta, PackOptions, PackWriter};

fn find_cc() -> Option<&'static str> {
    ["cc", "gcc", "clang"].into_iter().find(|c| Command::new(c).arg("--version").output().is_ok_and(|o| o.status.success()))
}

fn static_lib() -> PathBuf {
    // El ejecutable del test no siempre vive en target/<perfil>/deps/: segun como
    // cargo resuelva el grafo, puede quedar en target/<perfil>/build/<pkg>/<hash>/out/.
    // En vez de suponer cuantos niveles hay que subir, se busca hacia arriba el
    // directorio que contiene "build/<pkg>": ese es el directorio del perfil.
    let exe = std::env::current_exe().unwrap();
    let profile_dir: PathBuf = exe
        .ancestors()
        .skip(1)
        .find(|d| d.join("build").join("tamila-ffi").is_dir())
        .map(|d| d.to_path_buf())
        .unwrap_or_else(|| exe.parent().unwrap().parent().unwrap().to_path_buf());
    // Siempre se reconstruye con las MISMAS features que este test: `cargo test` no regenera la staticlib y
    // una copia vieja (p. ej. de otro conjunto de features) daría errores de enlace engañosos.
    let mut cmd = Command::new(env!("CARGO"));
    cmd.args(["build", "-p", "tamila-ffi", "--manifest-path", concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")]);
    if !cfg!(feature = "vcs") { cmd.arg("--no-default-features"); }
    if profile_dir.ends_with("release") { cmd.arg("--release"); }
    assert!(cmd.status().unwrap().success(), "cargo build falló");
    let lib = profile_dir.join("libtamila.a");
    if lib.exists() {
        return lib;
    }
    // Fallback: la staticlib queda tambien en los directorios de salida del build
    // script (target/<perfil>/build/tamila-ffi/<hash>/out/libtamila.a), que es la
    // que enlaza el programa C. El hash cambia entre invocaciones, asi que se buscan
    // todas y se toma la mas reciente en vez de suponer una ruta fija.
    let build_dir = profile_dir.join("build").join("tamila-ffi");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&build_dir) {
        for entry in entries.flatten() {
            let candidate = entry.path().join("out").join("libtamila.a");
            if let Ok(meta) = std::fs::metadata(&candidate) {
                if let Ok(mtime) = meta.modified() {
                    if best.as_ref().map_or(true, |(t, _)| mtime > *t) {
                        best = Some((mtime, candidate));
                    }
                }
            }
        }
    }
    match best {
        Some((_, path)) => path,
        None => panic!(
            "no se encuentra libtamila.a en {} ni en {}",
            lib.display(),
            build_dir.display()
        ),
    }
}

fn build_c(cc: &str, src: &str, exe: &std::path::Path) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"]).arg(root.join("include"))
        .arg(root.join(src)).arg(static_lib()).args(["-lpthread", "-ldl", "-lm", "-o"]).arg(exe)
        .output().unwrap();
    assert!(out.status.success(), "compilación C falló:\n{}", String::from_utf8_lossy(&out.stderr));
}

#[cfg(feature = "vcs")]
#[test]
fn c_vcs_program_links_and_runs() {
    let Some(cc) = find_cc() else { eprintln!("sin compilador C: se omite"); return };
    let dir = tempfile::tempdir().unwrap();
    let (exe, proj) = (dir.path().join("vcs_smoke"), dir.path().join("proj"));
    std::fs::create_dir(&proj).unwrap();
    build_c(cc, "tests/c/vcs_smoke.c", &exe);
    let run = Command::new(&exe).arg(&proj).output().unwrap();
    assert!(run.status.success(), "el programa C falló: {}\n{}", String::from_utf8_lossy(&run.stderr), String::from_utf8_lossy(&run.stdout));
    assert!(String::from_utf8_lossy(&run.stdout).contains("vcs OK"));
}

#[test]
fn c_program_links_and_runs() {
    let Some(cc) = find_cc() else { eprintln!("sin compilador C: se omite"); return };
    let dir = tempfile::tempdir().unwrap();
    let mut w = PackWriter::new(Vec::new(), PackOptions::default()).unwrap();
    w.add_bytes("hello.txt", FileMeta::FILE, b"hola desde C").unwrap();
    let pack = dir.path().join("p.tpk");
    std::fs::write(&pack, w.finish().unwrap().0).unwrap();

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let exe = dir.path().join("smoke");
    let out = Command::new(cc)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-I"]).arg(root.join("include"))
        .arg(root.join("tests/c/smoke.c")).arg(static_lib()).args(["-lpthread", "-ldl", "-lm", "-o"]).arg(&exe)
        .output().unwrap();
    assert!(out.status.success(), "compilación C falló:\n{}", String::from_utf8_lossy(&out.stderr));

    let run = Command::new(&exe).arg(&pack).output().unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success(), "el programa C falló: {}\n{stdout}", String::from_utf8_lossy(&run.stderr));
    assert!(stdout.contains("hola desde C") && stdout.contains("OK"), "{stdout}");
}
