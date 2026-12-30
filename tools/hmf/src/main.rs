use std::{error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["pack", src, dst] | ["pack", src, dst, "--ktx2"] => {
            let input = fs::read(src)?;
            let mut imp = hmf::import::from_gltf(&input, std::path::Path::new(src).parent())?;
            if a.len() == 4 { hmf::ktx2::encode(&mut imp.chunks)?; }
            let out = hmf::write(&imp.chunks)?;
            fs::write(dst, &out)?;
            for w in imp.warnings { eprintln!("aviso: {w}"); }
            println!("{} -> {} bytes ({:.1}%)", input.len(), out.len(), out.len() as f64 * 100.0 / input.len() as f64);
        }
        ["unpack", src, dst] => {
            let chunks = hmf::read(&fs::read(src)?)?;
            let dst = std::path::Path::new(dst);
            if dst.extension().is_some_and(|e| e == "gltf") {
                let (mut doc, bin) = hmf::export::to_gltf(&chunks)?;
                let side = dst.with_extension("bin");
                doc["buffers"][0]["uri"] = side.file_name().and_then(|n| n.to_str()).ok_or("nombre inválido")?.into();
                fs::write(&side, bin)?;
                fs::write(dst, serde_json::to_vec_pretty(&doc)?)?;
            } else {
                fs::write(dst, hmf::export::to_glb(&chunks)?)?;
            }
        }
        ["info", path] => {
            for c in hmf::read(&fs::read(path)?)? {
                println!("{} {:>10} bytes", String::from_utf8_lossy(&c.id), c.data.len());
            }
        }
        _ => return Err("uso: hmf pack <in.glb> <out.hmf> [--ktx2] | hmf unpack <a.hmf> <out.glb|out.gltf> | hmf info <a.hmf>".into()),
    }
    Ok(())
}
