//! Chunk ANIM: name, duration f32, track_count u32; por track: bone u8, path u8 (0 T, 1 R, 2 S),
//! interp u8 (0 lineal, 1 step), relleno u8, keys u32, times f32[n], valores (R: snorm16x4; T/S: f32x3).
use crate::{Chunk, Error, Result, err, vertex::snorm16};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

pub struct Track { pub bone: u8, pub path: u8, pub step: bool, pub times: Vec<f32>, pub values: Vec<[f32; 4]> }
pub struct Animation { pub name: String, pub duration: f32, pub tracks: Vec<Track> }

/// `pre[i]`: transformación estática de los nodos intermedios que no son huesos.
pub fn import<'a>(
    doc: &'a gltf::Gltf,
    buf: impl Clone + Fn(gltf::Buffer<'a>) -> Option<&'a [u8]>,
    bone_of: &HashMap<usize, usize>,
    pre: &HashMap<usize, Mat4>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Chunk>> {
    use gltf::animation::{Interpolation as I, util::ReadOutputs as O};
    let mut out = Vec::new();
    for anim in doc.animations() {
        let mut tracks = Vec::new();
        let mut duration = 0f32;
        for ch in anim.channels() {
            let node = ch.target().node().index();
            let Some(&bone) = bone_of.get(&node) else {
                warnings.push("animación de un nodo que no es hueso omitida".into());
                continue;
            };
            let r = ch.reader(buf.clone());
            let times: Vec<f32> = r.read_inputs().ok_or(Error("animación sin tiempos".into()))?.collect();
            let (ps, pr, _) = pre[&node].to_scale_rotation_translation();
            if !ps.abs_diff_eq(Vec3::splat(ps.x), 1e-4) { warnings.push("escala no uniforme sobre hueso animado".into()); }
            let v3 = |v: [f32; 3], f: &dyn Fn(Vec3) -> Vec3| { let p = f(v.into()); [p.x, p.y, p.z, 0.0] };
            let (path, mut values): (u8, Vec<[f32; 4]>) = match r.read_outputs().ok_or(Error("animación sin valores".into()))? {
                O::Translations(it) => (0, it.map(|v| v3(v, &|p| pre[&node].transform_point3(p))).collect()),
                O::Rotations(it) => (1, it.into_f32().map(|q| (pr * Quat::from_array(q)).normalize().to_array()).collect()),
                O::Scales(it) => (2, it.map(|v| v3(v, &|s| s * ps)).collect()),
                O::MorphTargetWeights(_) => {
                    warnings.push("animación de morphs omitida".into());
                    continue;
                }
            };
            let interp = ch.sampler().interpolation();
            if interp == I::CubicSpline {
                warnings.push("cubic spline convertida a lineal".into());
                values = values.chunks_exact(3).map(|c| c[1]).collect();
                // Las tangentes no llevan la traslación; solo se conserva el valor central.
            }
            if times.is_empty() || times.len() != values.len() || !times.is_sorted() {
                return err("track de animación inválido");
            }
            duration = duration.max(times[times.len() - 1]);
            // Track constante: basta una clave.
            let constant = values.iter().all(|v| v.iter().zip(values[0]).all(|(a, b)| (a - b).abs() < 1e-6));
            let n = if constant { 1 } else { times.len() };
            tracks.push(Track { bone: bone as u8, path, step: interp == I::Step, times: times[..n].to_vec(), values: values[..n].to_vec() });
        }
        if tracks.is_empty() { continue; }
        let name = anim.name().unwrap_or("");
        let mut d = (name.len().min(65535) as u16).to_le_bytes().to_vec();
        d.extend_from_slice(&name.as_bytes()[..name.len().min(65535)]);
        d.extend_from_slice(&duration.to_le_bytes());
        d.extend_from_slice(&(tracks.len() as u32).to_le_bytes());
        for t in tracks {
            d.extend_from_slice(&[t.bone, t.path, t.step as u8, 0]);
            d.extend_from_slice(&(t.times.len() as u32).to_le_bytes());
            for x in &t.times { d.extend_from_slice(&x.to_le_bytes()); }
            for v in &t.values {
                if t.path == 1 {
                    for x in v { d.extend_from_slice(&snorm16(*x).to_le_bytes()); }
                } else {
                    for x in &v[..3] { d.extend_from_slice(&x.to_le_bytes()); }
                }
            }
        }
        out.push(Chunk { id: *b"ANIM", flags: 0, data: d });
    }
    Ok(out)
}

pub fn parse(mut d: &[u8], bones: usize) -> Result<Animation> {
    fn take<'a>(d: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
        if n > d.len() { return err("ANIM truncado"); }
        let (a, b) = d.split_at(n);
        *d = b;
        Ok(a)
    }
    let u32_of = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    let f32_of = |b: &[u8]| f32::from_bits(u32_of(b));
    let len = u16::from_le_bytes(take(&mut d, 2)?.try_into().unwrap()) as usize;
    let name = String::from_utf8_lossy(take(&mut d, len)?).into_owned();
    let duration = f32_of(take(&mut d, 4)?);
    let count = u32_of(take(&mut d, 4)?);
    if count > 1024 { return err("demasiados tracks"); }
    let mut tracks = Vec::new();
    for _ in 0..count {
        let h = take(&mut d, 4)?;
        let (bone, path, step) = (h[0], h[1], h[2] == 1);
        let n = u32_of(take(&mut d, 4)?) as usize;
        if bone as usize >= bones || path > 2 || n == 0 || n > 1 << 20 { return err("track inválido"); }
        let times = take(&mut d, n * 4)?.chunks_exact(4).map(f32_of).collect();
        let values = if path == 1 {
            take(&mut d, n * 8)?.chunks_exact(8).map(|v| std::array::from_fn(|k| i16::from_le_bytes([v[k * 2], v[k * 2 + 1]]) as f32 / 32767.0)).collect()
        } else {
            take(&mut d, n * 12)?.chunks_exact(12).map(|v| [f32_of(&v[..4]), f32_of(&v[4..8]), f32_of(&v[8..]), 0.0]).collect()
        };
        tracks.push(Track { bone, path, step, times, values });
    }
    Ok(Animation { name, duration, tracks })
}
