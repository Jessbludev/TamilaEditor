//! Recodifica TEX a KTX2 con el codificador externo `basisu` (variable HMF_BASISU o PATH).
use crate::{Chunk, Error, Result, err};
use std::{collections::HashMap, fs, process::Command};

pub fn encode(chunks: &mut [Chunk]) -> Result<()> {
    let bin = std::env::var("HMF_BASISU").unwrap_or_else(|_| "basisu".into());
    let io = |e: std::io::Error| Error(format!("{bin}: {e}"));
    // Uso de cada imagen según los materiales: ranuras MR/AO = lineal, normal = UASTC.
    let mats = chunks.iter().find(|c| c.id == *b"MAT ").map(|c| c.data.clone()).unwrap_or_default();
    let used = |img: u32, slot: usize| mats.chunks_exact(64).any(|m| m[40 + slot * 4..][..4] == img.to_le_bytes());
    let dir = std::env::temp_dir().join(format!("hmf-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(io)?;
    let mut cache: HashMap<(blake3::Hash, u8), Vec<u8>> = HashMap::new();
    let result = (|| {
        for (i, c) in chunks.iter_mut().filter(|c| c.id == *b"TEX ").enumerate() {
            let img = i as u32;
            let kind = if used(img, 2) { 2 } else if used(img, 1) || used(img, 3) { 1 } else { 0 };
            let key = (blake3::hash(&c.data), kind);
            if !cache.contains_key(&key) {
                let src = dir.join(if c.flags == 1 { "in.png" } else { "in.jpg" });
                let dst = dir.join("out.ktx2");
                fs::write(&src, &c.data).map_err(io)?;
                let args: &[&str] = match kind {
                    2 => &["-uastc", "-uastc_rdo_l", "1.0", "-normal_map"],
                    1 => &["-q", "128", "-linear"],
                    _ => &["-q", "128"],
                };
                let out = Command::new(&bin).args(["-ktx2", "-mipmap"]).args(args)
                    .arg("-output_file").arg(&dst).arg("-file").arg(&src).output().map_err(io)?;
                if !out.status.success() { return err(format!("basisu falló en la imagen {img}")); }
                cache.insert(key, fs::read(&dst).map_err(io)?);
                fs::remove_file(&dst).map_err(io)?;
            }
            c.data = cache[&key].clone();
            c.flags = 3;
        }
        Ok(())
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}
