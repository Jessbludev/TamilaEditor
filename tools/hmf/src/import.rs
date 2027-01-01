//! GLB -> chunks HMF1.
use crate::{COLR_RGBA8, Chunk, Error, Result, err, vertex::*};
use glam::{Mat3, Mat4, Vec3};
use base64::Engine;
use std::{collections::HashMap, path::{Component, Path}};

pub struct Imported {
    pub chunks: Vec<Chunk>,
    /// Datos del origen que HMF1 v1 no conserva.
    pub warnings: Vec<String>,
}

/// data: URI o archivo relativo dentro de la carpeta del modelo.
fn resolve(uri: &str, base: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (_, b64) = data.split_once(";base64,").ok_or(Error("data URI sin base64".into()))?;
        return base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| Error(e.to_string()));
    }
    let name = uri.replace("%20", " ");
    let rel = Path::new(&name);
    if name.contains(':') || !rel.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return err(format!("URI no permitida: {uri}"));
    }
    let base = base.ok_or(Error("el modelo usa archivos externos".into()))?;
    std::fs::read(base.join(rel)).map_err(|e| Error(format!("{uri}: {e}")))
}

pub fn from_glb(bytes: &[u8]) -> Result<Imported> { from_gltf(bytes, None) }

/// Acepta GLB o .gltf; `base` es la carpeta para buffers e imágenes externos.
pub fn from_gltf(bytes: &[u8], base: Option<&Path>) -> Result<Imported> {
    let doc = gltf::Gltf::from_slice(bytes).map_err(|e| Error(e.to_string()))?;
    let bufs: Vec<Vec<u8>> = doc.buffers().map(|b| {
        let data = match b.source() {
            gltf::buffer::Source::Bin => doc.blob.clone().ok_or(Error("falta el binario".into()))?,
            gltf::buffer::Source::Uri(u) => resolve(u, base)?,
        };
        if data.len() < b.length() { return err("buffer truncado"); }
        Ok(data)
    }).collect::<Result<_>>()?;
    let buf = |b: gltf::Buffer| bufs.get(b.index()).map(Vec::as_slice);
    let mut warnings = Vec::new();

    // Jerarquía y transformaciones globales (padres antes que hijos).
    let n = doc.nodes().len();
    let mut parent = vec![None; n];
    for node in doc.nodes() {
        for c in node.children() { parent[c.index()] = Some(node.index()); }
    }
    let nodes: Vec<_> = doc.nodes().collect();
    let mut world = vec![Mat4::IDENTITY; n];
    let mut order = Vec::with_capacity(n);
    let mut stack: Vec<usize> = (0..n).filter(|&i| parent[i].is_none()).collect();
    while let Some(i) = stack.pop() {
        let local = Mat4::from_cols_array_2d(&nodes[i].transform().matrix());
        world[i] = parent[i].map_or(local, |p: usize| world[p] * local);
        order.push(i);
        stack.extend(nodes[i].children().map(|c| c.index()));
    }

    // Une todos los skins en un único esqueleto.
    let mut ibm: HashMap<usize, Mat4> = HashMap::new();
    for skin in doc.skins() {
        let mats: Option<Vec<_>> = skin.reader(buf).read_inverse_bind_matrices()
            .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect());
        for (k, j) in skin.joints().enumerate() {
            let m = match &mats {
                Some(v) => *v.get(k).ok_or(Error("faltan inverse bind matrices".into()))?,
                None => Mat4::IDENTITY,
            };
            if let Some(old) = ibm.insert(j.index(), m) {
                if !old.abs_diff_eq(m, 1e-4) { return err("skins con bind pose distinta para un hueso"); }
            }
        }
    }
    let bones: Vec<usize> = order.iter().copied().filter(|i| ibm.contains_key(i)).collect();
    if bones.len() > 256 { return err("más de 256 huesos"); }
    let bone_of: HashMap<usize, usize> = bones.iter().enumerate().map(|(b, &i)| (i, b)).collect();

    let mut skel = (bones.len() as u32).to_le_bytes().to_vec();
    for &i in &bones {
        let mut p = parent[i];
        while let Some(x) = p {
            if bone_of.contains_key(&x) { break; }
            p = parent[x];
        }
        let local = p.map_or(world[i], |p| world[p].inverse() * world[i]);
        let (s, r, t) = local.to_scale_rotation_translation();
        skel.extend_from_slice(&p.map_or(-1, |p| bone_of[&p] as i32).to_le_bytes());
        let floats = ibm[&i].to_cols_array().into_iter()
            .chain(t.to_array()).chain(r.to_array()).chain(s.to_array());
        for f in floats { skel.extend_from_slice(&f.to_le_bytes()); }
        let name = nodes[i].name().unwrap_or("").as_bytes();
        let len = u16::try_from(name.len()).map_err(|_| Error("nombre de hueso muy largo".into()))?;
        skel.extend_from_slice(&len.to_le_bytes());
        skel.extend_from_slice(name);
    }
    let mut chunks = vec![Chunk { id: *b"SKEL", flags: 0, data: skel }];
    let pre: HashMap<usize, Mat4> = bones.iter().map(|&i| {
        let mut p = parent[i];
        while let Some(x) = p {
            if bone_of.contains_key(&x) { break; }
            p = parent[x];
        }
        let m = if p == parent[i] { Mat4::IDENTITY } else {
            p.map_or(Mat4::IDENTITY, |p| world[p].inverse()) * parent[i].map_or(Mat4::IDENTITY, |q| world[q])
        };
        (i, m)
    }).collect();
    chunks.extend(crate::anim::import(&doc, buf, &bone_of, &pre, &mut warnings)?);

    let mut groups = Vec::new();
    let mut group = 0u16;
    for &ni in &order {
        let node = &nodes[ni];
        let Some(mesh) = node.mesh() else { continue };
        let skin: Option<Vec<usize>> =
            node.skin().map(|s| s.joints().map(|j| bone_of[&j.index()]).collect());
        // Accesorio rígido: se ata al hueso ancestro más cercano.
        let mut rigid = None;
        if skin.is_none() && !bones.is_empty() {
            let mut p = Some(ni);
            while let Some(x) = p {
                if bone_of.contains_key(&x) { break; }
                p = parent[x];
            }
            let j = p.ok_or(Error(format!("el nodo {ni} tiene mesh sin skin ni hueso ancestro")))?;
            rigid = Some((j, bone_of[&j] as u8));
        }
        let xf = match rigid {
            Some((j, _)) => (world[j] * ibm[&j]).inverse() * world[ni],
            None if skin.is_some() => Mat4::IDENTITY,
            None => world[ni],
        };
        let gname = mesh.name().or(node.name()).unwrap_or("").as_bytes();
        let glen = u16::try_from(gname.len()).map_err(|_| Error("nombre muy largo".into()))?;
        groups.extend_from_slice(&glen.to_le_bytes());
        groups.extend_from_slice(gname);
        let nm = Mat3::from_mat4(xf).inverse().transpose();
        let flip = xf.determinant() < 0.0;

        // Nombres de morphs (expresiones) según la convención extras.targetNames.
        let target_names = |extras: &gltf::json::Extras| -> Option<Vec<String>> {
            let v: serde_json::Value = serde_json::from_str(extras.as_ref()?.get()).ok()?;
            serde_json::from_value(v.get("targetNames")?.clone()).ok()
        };

        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles { return err("solo triángulos"); }
            for (sem, _) in prim.attributes() {
                use gltf::Semantic as S;
                if matches!(sem, S::Colors(1..) | S::TexCoords(1..) | S::Joints(1..) | S::Weights(1..)) {
                    warnings.push(format!("atributo {sem:?} omitido (nodo {ni})"));
                }
            }
            let r = prim.reader(buf);
            let pos: Vec<Vec3> = r.read_positions().ok_or(Error("falta POSITION".into()))?
                .map(|p| xf.transform_point3(p.into())).collect();
            let count = pos.len();
            if count == 0 { return err("primitiva vacía"); }
            let normals: Vec<[f32; 3]> = r.read_normals().ok_or(Error("falta NORMAL".into()))?.collect();
            let tangents: Option<Vec<[f32; 4]>> = r.read_tangents().map(Iterator::collect);
            let uvs: Vec<[f32; 2]> = r.read_tex_coords(0)
                .map_or_else(|| vec![[0.0; 2]; count], |t| t.into_f32().collect());
            let joints: Vec<[u16; 4]> = r.read_joints(0).map_or_else(Vec::new, |j| j.into_u16().collect());
            let weights: Vec<[f32; 4]> = r.read_weights(0).map_or_else(Vec::new, |w| w.into_f32().collect());
            if normals.len() != count || uvs.len() != count
                || tangents.as_ref().is_some_and(|t| t.len() != count)
                || (skin.is_some() && (joints.len() != count || weights.len() != count))
            {
                return err("atributos con conteos distintos o faltantes");
            }

            let colors: Option<Vec<[u8; 4]>> = r.read_colors(0).map(|c| c.into_rgba_u8().collect());
            if colors.as_ref().is_some_and(|c| c.len() != count) {
                return err("COLOR_0 con conteo distinto");
            }

            let src_indices: Vec<u32> = r.read_indices()
                .map_or_else(|| (0..count as u32).collect(), |i| i.into_u32().collect());
            if src_indices.len() % 3 != 0 || src_indices.iter().any(|&i| i as usize >= count) {
                return err("índices inválidos");
            }
            // Solo los vértices que usa esta primitiva, en orden de primer uso.
            let mut remap = vec![u32::MAX; count];
            let mut used = Vec::new();
            let mut indices: Vec<u32> = src_indices.iter().map(|&i| {
                let slot = &mut remap[i as usize];
                if *slot == u32::MAX {
                    *slot = used.len() as u32;
                    used.push(i as usize);
                }
                *slot
            }).collect();
            if used.is_empty() { return err("primitiva sin triángulos"); }
            let (lo, hi) = used.iter().fold((Vec3::MAX, Vec3::MIN), |(l, h), &i| (l.min(pos[i]), h.max(pos[i])));
            let center = (lo + hi) * 0.5;
            let half = ((hi - lo) * 0.5).max(Vec3::splat(1e-6));
            let (mut uv_lo, mut uv_hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for uv in used.iter().map(|&i| uvs[i]) {
                for k in 0..2 { uv_lo[k] = uv_lo[k].min(uv[k]); uv_hi[k] = uv_hi[k].max(uv[k]); }
            }
            let uv_size = [(uv_hi[0] - uv_lo[0]).max(1e-6), (uv_hi[1] - uv_lo[1]).max(1e-6)];

            if flip { indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2)); }

            let isize: u32 = if used.len() <= 65535 { 2 } else { 4 };
            let material = prim.material().index().map_or(u32::MAX, |m| m as u32);
            let mut d = Vec::with_capacity(64 + used.len() * 24 + indices.len() * isize as usize);
            for v in [used.len() as u32, indices.len() as u32, material, isize] { d.extend_from_slice(&v.to_le_bytes()); }
            for f in center.to_array().into_iter().chain(half.to_array()).chain(uv_lo).chain(uv_size) {
                d.extend_from_slice(&f.to_le_bytes());
            }
            d.resize(64, 0);

            for &i in &used {
                let p = ((pos[i] - center) / half).to_array();
                let (tan, sign) = match &tangents {
                    Some(t) => {
                        let v = xf.transform_vector3(Vec3::new(t[i][0], t[i][1], t[i][2])).normalize_or_zero();
                        let sign = if (t[i][3] < 0.0) != flip { -1 } else { 1 };
                        (oct_encode(v.to_array()), sign)
                    }
                    None => ([0; 2], 0),
                };
                let (mut j8, mut w8) = ([0u8; 4], [0u8; 4]);
                if let Some((_, b)) = rigid { (j8[0], w8[0]) = (b, 255); }
                if let Some(map) = &skin {
                    w8 = weights8(weights[i]);
                    for k in 0..4 {
                        if w8[k] == 0 { continue; }
                        j8[k] = *map.get(joints[i][k] as usize)
                            .ok_or(Error("joint fuera de rango".into()))? as u8;
                    }
                }
                Vertex {
                    pos: [snorm16(p[0]), snorm16(p[1]), snorm16(p[2]), sign],
                    normal: oct_encode((nm * Vec3::from(normals[i])).normalize_or_zero().to_array()),
                    tangent: tan,
                    uv: [unorm16((uvs[i][0] - uv_lo[0]) / uv_size[0]), unorm16((uvs[i][1] - uv_lo[1]) / uv_size[1])],
                    joints: j8,
                    weights: w8,
                }
                .write(&mut d);
            }
            for i in indices {
                d.extend_from_slice(&i.to_le_bytes()[..isize as usize]);
            }
            chunks.push(Chunk { id: *b"MESH", flags: group, data: d });

            // MORF sigue a su MESH: deltas dispersos, solo vértices que cambian.
            if prim.morph_targets().len() > 0 {
                let names = target_names(prim.extras()).or_else(|| target_names(mesh.extras())).unwrap_or_default();
                let mut m = (prim.morph_targets().len() as u32).to_le_bytes().to_vec();
                for (t, (dp, dn, _)) in r.read_morph_targets().enumerate() {
                    let dp: Option<Vec<[f32; 3]>> = dp.map(Iterator::collect);
                    let dn: Option<Vec<[f32; 3]>> = dn.map(Iterator::collect);
                    if [&dp, &dn].iter().any(|d| d.as_ref().is_some_and(|d| d.len() != count)) {
                        return err("morph con conteo distinto");
                    }
                    let deltas: Vec<(u32, Vec3, Vec3)> = used.iter().enumerate().filter_map(|(new, &i)| {
                        let p = dp.as_ref().map_or(Vec3::ZERO, |d| xf.transform_vector3(d[i].into()));
                        // Delta de la normal ya transformada, rango [-2, 2].
                        let n = dn.as_ref().map_or(Vec3::ZERO, |d| {
                            let base = nm * Vec3::from(normals[i]);
                            (base + nm * Vec3::from(d[i])).normalize_or_zero() - base.normalize_or_zero()
                        });
                        (p.abs().max_element() > 1e-5 || n.abs().max_element() > 0.01).then_some((new as u32, p, n))
                    }).collect();
                    let scale = deltas.iter().fold(0f32, |s, d| s.max(d.1.abs().max_element())).max(1e-6);
                    let name = names.get(t).map_or("", String::as_str).as_bytes();
                    let len = u16::try_from(name.len()).map_err(|_| Error("nombre de morph muy largo".into()))?;
                    m.extend_from_slice(&len.to_le_bytes());
                    m.extend_from_slice(name);
                    m.extend_from_slice(&(deltas.len() as u32).to_le_bytes());
                    m.extend_from_slice(&scale.to_le_bytes());
                    for (i, p, n) in deltas {
                        m.extend_from_slice(&i.to_le_bytes());
                        for v in (p / scale).to_array() { m.extend_from_slice(&snorm16(v).to_le_bytes()); }
                        for v in (n * 0.5).to_array() { m.push((v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8); }
                        m.push(0);
                    }
                }
                chunks.push(Chunk { id: *b"MORF", flags: 0, data: m });
            }

            // COLR va tras MESH (y su MORF): un RGBA8 lineal por vértice usado.
            if let Some(c) = &colors {
                let data = used.iter().flat_map(|&i| c[i]).collect();
                chunks.push(Chunk { id: *b"COLR", flags: COLR_RGBA8, data });
            }
        }
        group = group.checked_add(1).ok_or(Error("demasiados meshes".into()))?;
    }

    chunks.push(Chunk { id: *b"GRUP", flags: 0, data: groups });
    if doc.samplers().any(|s| s.wrap_s() != gltf::texture::WrappingMode::Repeat || s.wrap_t() != gltf::texture::WrappingMode::Repeat) {
        warnings.push("modo de repetición de textura omitido".into());
    }
    if doc.materials().any(|m| m.normal_texture().is_some_and(|t| t.scale() != 1.0) || m.occlusion_texture().is_some_and(|t| t.strength() != 1.0)) {
        warnings.push("escala de normal o intensidad de oclusión omitida".into());
    }

    // Materiales: 64 bytes fijos cada uno.
    let mut mats = Vec::new();
    for m in doc.materials() {
        let p = m.pbr_metallic_roughness();
        let e = m.emissive_factor();
        let slots = [
            p.base_color_texture().map(|t| (t.texture(), t.tex_coord())),
            p.metallic_roughness_texture().map(|t| (t.texture(), t.tex_coord())),
            m.normal_texture().map(|t| (t.texture(), t.tex_coord())),
            m.occlusion_texture().map(|t| (t.texture(), t.tex_coord())),
            m.emissive_texture().map(|t| (t.texture(), t.tex_coord())),
        ];
        let factors = p.base_color_factor().into_iter()
            .chain([p.metallic_factor(), p.roughness_factor()]).chain(e)
            .chain([m.alpha_cutoff().unwrap_or(0.5)]);
        let start = mats.len();
        for f in factors { mats.extend_from_slice(&f.to_le_bytes()); }
        for s in slots {
            if s.as_ref().is_some_and(|s| s.1 != 0) { warnings.push("textura usa UV != 0".into()); }
            let img = s.map_or(u32::MAX, |s| s.0.source().index() as u32);
            mats.extend_from_slice(&img.to_le_bytes());
        }
        mats.extend_from_slice(&[m.alpha_mode() as u8, m.double_sided() as u8, m.unlit() as u8]);
        mats.resize(start + 64, 0);
    }
    chunks.push(Chunk { id: *b"MAT ", flags: 0, data: mats });

    // Texturas: bytes originales, sin pérdida (KTX2 en la siguiente fase).
    for img in doc.images() {
        let data = match img.source() {
            gltf::image::Source::View { view, .. } => bufs.get(view.buffer().index())
                .and_then(|b| b.get(view.offset()..view.offset() + view.length()))
                .ok_or(Error("imagen fuera de rango".into()))?.to_vec(),
            gltf::image::Source::Uri { uri, .. } => resolve(uri, base)?,
        };
        let flags = match data.as_slice() {
            [0x89, b'P', b'N', b'G', ..] => 1,
            [0xff, 0xd8, ..] => 2,
            _ => return err("imagen no soportada (solo PNG/JPEG)"),
        };
        chunks.push(Chunk { id: *b"TEX ", flags, data });
    }
    warnings.sort();
    warnings.dedup();
    Ok(Imported { chunks, warnings })
}
