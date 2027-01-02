//! Binario `hebras`. El coste que importa está en la librería:
//! simular O(guías), guardar 32 bytes por hebra, dibujar solo el LOD.

use hebras::deform::{deform_guides, Deform};
use hebras::format;
use hebras::gltf::{self, ExportOpts};
use hebras::groom::{self, footprint, GroomParams};
use hebras::math::Vec3;
use hebras::scalp::ellipsoid_scalp;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return ExitCode::SUCCESS;
    }
    match args[0].as_str() {
        "banco" | "bench" => bench(&args[1..]),
        "vectores" | "vectors" => vectors(),
        "sello" | "fingerprint" => sello(&args[1..]),
        "cuero" | "scalp" => cuero(&args[1..]),
        "generar" | "generate" => match generar(&args[1..], None) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("hebras: {e}");
                ExitCode::from(1)
            }
        },
        "importar" | "import" => {
            let input = flag(&args[1..], &["--entrada", "--in"]);
            match input {
                Some(path) => match generar(&args[1..], Some(path)) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("hebras: {e}");
                        ExitCode::from(1)
                    }
                },
                None => {
                    eprintln!("hebras: falta --entrada archivo.glb");
                    ExitCode::from(1)
                }
            }
        }
        other => {
            eprintln!("hebras: comando desconocido «{other}»");
            print_help();
            ExitCode::from(1)
        }
    }
}

fn print_help() {
    println!(
        "\
hebras — groom capilar por guías (cine: simulas curvas, no millones de pelos)

  hebras banco --hebras 1000000 --guias 160
  hebras generar --hebras 1000000 --guias 160 --grupos 18 --salida pelo.hbg --glb pelo.glb
  hebras importar --entrada personaje.vrm --malla Head --hebras 500000 --glb pelo.glb

Opciones
  --hebras, --strands     hebras compactas (por defecto 1000000 en banco, 200000 al generar)
  --guias, --guides       curvas que sí se deforman
  --grupos, --clumps      mechones con fase compartida
  --semilla, --seed
  --salida, --out         contenedor HEBRAS1 (.hbg), mapeable en memoria
  --glb                   glTF binario con PBR, cintas LOD, extensión SF_hair_groom
                          y, si el origen es VRM 1.0, conserva VRMC_vrm
  --cintas, --ribbons     hebras teseladas en la malla (LOD, no el canónico)
  --segmentos             puntos por cinta
  --malla, --mesh         nombre de malla del cuero (contiene)
  --curva, --bend         deformación de grupo hacia el viento
  --viento, --wind
  --tiempo, --time
  --rigidez, --stiffness  1 = reposo
  --grupo, --lock         1 = el mechón se mueve junto
  --esponjado, --fluff
  --sin-muelle            no escribe VRMC_springBone
"
    );
}

fn generar(args: &[String], input: Option<String>) -> Result<(), String> {
    let mut params = GroomParams::default();
    params.strands = num(args, &["--hebras", "--strands"]).unwrap_or(200_000.0) as u32;
    params.guides = num(args, &["--guias", "--guides"]).unwrap_or(140.0) as u32;
    params.clumps = num(args, &["--grupos", "--clumps"]).unwrap_or(18.0) as u32;
    params.seed = num(args, &["--semilla", "--seed"]).unwrap_or(7.0) as u32;
    if let Some(v) = num(args, &["--esponjado", "--fluff"]) {
        params.fluff = v as f32;
    }
    let mut deform = Deform::default();
    if let Some(v) = num(args, &["--curva", "--bend"]) {
        deform.bend = v as f32;
    }
    if let Some(v) = num(args, &["--viento", "--wind"]) {
        deform.wind = v as f32;
    }
    if let Some(v) = num(args, &["--tiempo", "--time"]) {
        deform.time = v as f32;
    }
    if let Some(v) = num(args, &["--rigidez", "--stiffness"]) {
        deform.stiffness = v as f32;
    }
    if let Some(v) = num(args, &["--grupo", "--lock"]) {
        deform.group_lock = v as f32;
    }
    deform.wind_dir = Vec3::new(1.0, 0.0, 0.12);

    let t0 = Instant::now();
    let (mut groom, source) = if let Some(path) = input {
        let src = gltf::load_source(std::path::Path::new(&path))?;
        let hint = flag(args, &["--malla", "--mesh"]);
        let scalp = gltf::scalp_from(&src.doc, &src.bin, hint.as_deref())?;
        let vrm = gltf::has_vrm(&src.doc);
        let groom = groom::generate(scalp, params);
        println!(
            "origen: {path}  ·  {}",
            if vrm { "VRM 1.0 conservado" } else { "glTF" }
        );
        (groom, Some(src))
    } else {
        let scalp = ellipsoid_scalp(0.90, 1.08, 0.86, 22, 32);
        (groom::generate(scalp, params), None)
    };
    let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    deform_guides(&mut groom, &deform);
    let sim_ms = t1.elapsed().as_secs_f64() * 1000.0;
    report(&groom, gen_ms, sim_ms);

    if let Some(path) = flag(args, &["--salida", "--out"]) {
        fs::write(&path, format::write_groom(&groom)).map_err(|e| e.to_string())?;
        println!("groom: {path}");
    }
    if let Some(path) = flag(args, &["--glb"]) {
        let ribbons = num(args, &["--cintas", "--ribbons"]).unwrap_or(8_000.0) as usize;
        let segments = num(args, &["--segmentos"]).unwrap_or(6.0) as usize;
        let opts = ExportOpts {
            ribbons: ribbons.min(80_000),
            segments,
            springs: !has(args, "--sin-muelle"),
            include_scalp: source.is_none(),
        };
        if source.as_ref().is_some_and(|s| gltf::find_head(&s.doc).is_none()) {
            eprintln!("aviso: el origen no tiene hueso de cabeza; el pelo queda suelto y no servirá para HMF");
        }
        let t2 = Instant::now();
        let glb = gltf::export_glb(&groom, source.as_ref(), &opts)?;
        fs::write(&path, glb).map_err(|e| e.to_string())?;
        println!(
            "glb: {path}  ·  cintas {}  ·  {:.1} ms",
            opts.ribbons,
            t2.elapsed().as_secs_f64() * 1000.0
        );
    }
    Ok(())
}

fn bench(args: &[String]) -> ExitCode {
    let strands = num(args, &["--hebras", "--strands"]).unwrap_or(1_000_000.0) as u32;
    let guides = num(args, &["--guias", "--guides"]).unwrap_or(160.0) as u32;
    let clumps = num(args, &["--grupos", "--clumps"]).unwrap_or(18.0) as u32;
    let mut params = GroomParams::default();
    params.strands = strands;
    params.guides = guides;
    params.clumps = clumps;
    let scalp = ellipsoid_scalp(0.90, 1.08, 0.86, 22, 32);
    let t0 = Instant::now();
    let mut groom = groom::generate(scalp, params);
    let gen_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut deform = Deform::default();
    deform.time = 0.35;
    let t1 = Instant::now();
    deform_guides(&mut groom, &deform);
    let sim_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let bytes = format::write_groom(&groom);
    report(&groom, gen_ms, sim_ms);
    println!("archivo HEBRAS1: {} bytes", bytes.len());
    let _ = bytes;
    ExitCode::SUCCESS
}

fn report(groom: &hebras::Groom, gen_ms: f64, sim_ms: f64) {
    let fp = footprint(
        groom.guides.len() as u32,
        groom.clumps.len() as u32,
        groom.instances.len() as u32,
    );
    let h = groom.instances.len().max(1) as f64;
    println!("hebras                 {:>12}", groom.instances.len());
    println!("guías (lo que se mueve){:>12}", groom.guides.len());
    println!("grupos                 {:>12}", groom.clumps.len());
    println!("bytes / hebra          {:>12}", fp.bytes_per_strand);
    println!("tabla de hebras        {:>12} B", fp.instance_bytes);
    println!("malla ingenua estimada {:>12} B", fp.naive_mesh_bytes);
    println!("generar                {:>12.2} ms   ({:.0} hebras/ms)", gen_ms, h / gen_ms.max(0.001));
    println!("deformar guías         {:>12.3} ms   O(G·C) = O({}·6)", sim_ms, groom.guides.len());
    println!("evaluar una hebra      O(segmentos)  ·  dibujar es O(cintas), no O(hebras)");
}

/// Escribe el cuero procedural como dato. El visor lo lee y por eso los dos
/// lados muestrean las mismas caras.
fn cuero(args: &[String]) -> ExitCode {
    let scalp = ellipsoid_scalp(0.90, 1.08, 0.86, hebras::parity::STACKS, hebras::parity::SLICES);
    let doc = hebras::scalp::to_json(&scalp);
    let text = hebras::json::to_string(&doc);
    match flag(args, &["--salida", "--out"]) {
        Some(path) => {
            if let Err(e) = fs::write(&path, text.as_bytes()) {
                eprintln!("hebras: {e}");
                return ExitCode::from(1);
            }
            println!("cuero: {path}  ·  {} caras", scalp.tris.len());
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

/// Huella del groom: el dorado que el espejo TS tiene que reproducir.
fn sello(args: &[String]) -> ExitCode {
    let scalp_path = flag(args, &["--cuero", "--scalp"]);
    let scalp = match scalp_path {
        Some(path) => {
            let raw = match fs::read_to_string(&path) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("hebras: {e}");
                    return ExitCode::from(1);
                }
            };
            let doc = match hebras::json::parse(&raw) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("hebras: {e}");
                    return ExitCode::from(1);
                }
            };
            match hebras::scalp::from_json(&doc) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("hebras: {e}");
                    return ExitCode::from(1);
                }
            }
        }
        None => ellipsoid_scalp(0.90, 1.08, 0.86, hebras::parity::STACKS, hebras::parity::SLICES),
    };
    let json = hebras::parity::fingerprint(&scalp);
    let text = hebras::json::to_string(&json);
    match flag(args, &["--salida", "--out"]) {
        Some(path) => {
            if let Err(e) = fs::write(&path, text.as_bytes()) {
                eprintln!("hebras: {e}");
                return ExitCode::from(1);
            }
            println!("sello: {path}");
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

/// Vectores del RNG: la puerta de paridad los contrasta con el espejo TS.
fn vectors() -> ExitCode {
    for line in hebras::parity_vectors(7, 64) {
        println!("{line}");
    }
    ExitCode::SUCCESS
}

fn flag(args: &[String], names: &[&str]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if names.iter().any(|n| args[i] == *n) {
            return args.get(i + 1).cloned();
        }
        i += 1;
    }
    None
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn num(args: &[String], names: &[&str]) -> Option<f64> {
    flag(args, names)?.parse().ok()
}

#[allow(dead_code)]
fn _path(p: String) -> PathBuf {
    PathBuf::from(p)
}
