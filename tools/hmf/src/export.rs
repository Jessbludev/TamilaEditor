//! HMF1 -> glTF 2.0 / GLB. Los chunks se tratan como entrada no confiable.
use crate::{COLR_RGBA8, Chunk, Error, Result, err, vertex::oct_decode};
use serde_json::{Value, json};
use std::{fs, process::Command};

struct Cur<'a>(&'a [u8]);
impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() { return err("chunk truncado"); }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u16(&mut self) -> Result<u16> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    fn u32(&mut self) -> Result<u32> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn f32(&mut self) -> Result<f32> { Ok(f32::from_bits(self.u32()?)) }
    fn f32s<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut a = [0.0; N];
        for v in &mut a { *v = self.f32()?; }
        Ok(a)
    }
    fn text(&mut self) -> Result<String> {
        let n = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
}

#[derive(Default)]
struct Out { bin: Vec<u8>, views: Vec<Value>, acc: Vec<Value> }
impl Out {
    fn view(&mut self, data: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        self.views.push(json!({"buffer":0,"byteOffset":self.bin.len(),"byteLength":data.len()}));
        self.bin.extend_from_slice(data);
        self.views.len() - 1
    }
    fn accessor(&mut self, data: &[u8], component: u32, kind: &str, count: usize) -> usize {
        let v = self.view(data);
        self.acc.push(json!({"bufferView":v,"componentType":component,"type":kind,"count":count}));
        self.acc.len() - 1
    }
    fn floats<const N: usize>(&mut self, d: &[[f32; N]]) -> usize {
        let bytes: Vec<u8> = d.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
        self.accessor(&bytes, 5126, ["SCALAR", "VEC2", "VEC3", "VEC4"][N - 1], d.len())
    }
    /// POSITION exige min/max.
    fn positions(&mut self, d: &[[f32; 3]]) -> usize {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in d { for k in 0..3 { lo[k] = lo[k].min(p[k]); hi[k] = hi[k].max(p[k]); } }
        let i = self.floats(d);
        self.acc[i]["min"] = json!(lo);
        self.acc[i]["max"] = json!(hi);
        i
    }
}

/// glTF no garantiza KTX2: se decodifica a PNG para que cualquier herramienta lo abra.
fn ktx2_to_png(data: &[u8]) -> Result<Vec<u8>> {
    let bin = std::env::var("HMF_BASISU").unwrap_or_else(|_| "basisu".into());
    let io = |e: std::io::Error| Error(format!("{bin}: {e}"));
    let dir = std::env::temp_dir().join(format!("hmf-dec-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(io)?;
    let run = (|| {
        fs::write(dir.join("t.ktx2"), data).map_err(io)?;
        let out = Command::new(&bin).current_dir(&dir).args(["-unpack", "-file", "t.ktx2"]).output().map_err(io)?;
        if !out.status.success() { return err("basisu no pudo decodificar"); }
        for f in fs::read_dir(&dir).map_err(io)? {
            let p = f.map_err(io)?.path();
            let n = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if n.contains("_rgba_BC7_RGBA_") && n.ends_with(".png") && (n.contains("level_0") || n.contains("_0_0000")) {
                return fs::read(p).map_err(io);
            }
        }
        err("basisu no generó PNG")
    })();
    let _ = fs::remove_dir_all(&dir);
    run
}

/// Devuelve (JSON glTF, binario).
pub fn to_gltf(chunks: &[Chunk]) -> Result<(Value, Vec<u8>)> {
    let mut o = Out::default();
    let find = |id: &[u8; 4]| chunks.iter().find(|c| &c.id == id).map(|c| c.data.as_slice());

    let mut s = Cur(find(b"SKEL").ok_or(Error("falta SKEL".into()))?);
    let nb = s.u32()? as usize;
    if nb > 256 { return err("demasiados huesos"); }
    let mut nodes = Vec::new();
    let mut roots = Vec::new();
    let mut children = vec![Vec::new(); nb];
    let mut ibm = Vec::new();
    for i in 0..nb {
        let parent = s.u32()? as i32;
        ibm.push(s.f32s::<16>()?);
        let (t, r, sc) = (s.f32s::<3>()?, s.f32s::<4>()?, s.f32s::<3>()?);
        nodes.push(json!({"name": s.text()?, "translation": t, "rotation": r, "scale": sc}));
        match usize::try_from(parent) {
            Ok(p) if p < i => children[p].push(i),
            Ok(_) => return err("jerarquía inválida"),
            Err(_) => roots.push(i),
        }
    }
    for (i, c) in children.into_iter().enumerate() {
        if !c.is_empty() { nodes[i]["children"] = json!(c); }
    }
    let skins = if nb > 0 {
        let m = o.floats(&ibm.iter().flat_map(|m| m.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]])).collect::<Vec<_>>());
        o.acc[m]["type"] = json!("MAT4");
        o.acc[m]["count"] = json!(nb);
        json!([{"joints": (0..nb).collect::<Vec<_>>(), "inverseBindMatrices": m}])
    } else {
        Value::Null
    };

    let mat_data = find(b"MAT ").unwrap_or_default();
    let mat_count = mat_data.len() / 64;
    let mut group_names = Vec::new();
    if let Some(g) = find(b"GRUP") {
        let mut c = Cur(g);
        while !c.0.is_empty() { group_names.push(c.text()?); }
    }

    // (grupo, primitiva, nombres de morph)
    let mut prims: Vec<(usize, Value, Vec<String>)> = Vec::new();
    for (k, c) in chunks.iter().enumerate().filter(|(_, c)| c.id == *b"MESH") {
        let mut h = Cur(&c.data);
        let (vc, ic, material, isize) = (h.u32()? as usize, h.u32()? as usize, h.u32()?, h.u32()? as usize);
        let (center, half, uv_lo, uv_size) = (h.f32s::<3>()?, h.f32s::<3>()?, h.f32s::<2>()?, h.f32s::<2>()?);
        h.take(8)?;
        if isize != 2 && isize != 4 { return err("tamaño de índice inválido"); }
        let verts = h.take(vc.checked_mul(24).ok_or(Error("desborde".into()))?)?;
        let idx = h.take(ic.checked_mul(isize).ok_or(Error("desborde".into()))?)?;
        if idx.chunks_exact(isize).any(|b| b.iter().rev().fold(0usize, |a, &x| a << 8 | x as usize) >= vc) {
            return err("índice fuera de rango");
        }
        let (mut pos, mut nor, mut tan, mut uv) = (vec![], vec![], vec![], vec![]);
        let (mut joints, mut weights) = (vec![], vec![]);
        for v in verts.chunks_exact(24) {
            let i16_at = |i: usize| i16::from_le_bytes([v[i], v[i + 1]]);
            let u16_at = |i: usize| u16::from_le_bytes([v[i], v[i + 1]]) as f32 / 65535.0;
            pos.push(std::array::from_fn(|a| center[a] + i16_at(a * 2) as f32 / 32767.0 * half[a]));
            nor.push(oct_decode([v[8] as i8, v[9] as i8]));
            let t = oct_decode([v[10] as i8, v[11] as i8]);
            tan.push([t[0], t[1], t[2], i16_at(6) as f32]);
            uv.push([uv_lo[0] + u16_at(12) * uv_size[0], uv_lo[1] + u16_at(14) * uv_size[1]]);
            if nb > 0 {
                if v[16..20].iter().any(|&j| j as usize >= nb) { return err("joint fuera de rango"); }
                joints.extend_from_slice(&v[16..20]);
                weights.extend_from_slice(&v[20..24]);
            }
        }
        let mut attrs = json!({"POSITION": o.positions(&pos), "NORMAL": o.floats(&nor), "TEXCOORD_0": o.floats(&uv)});
        if tan.iter().all(|t| t[3] != 0.0) { attrs["TANGENT"] = json!(o.floats(&tan)); }
        if nb > 0 {
            attrs["JOINTS_0"] = json!(o.accessor(&joints, 5121, "VEC4", vc));
            let w = o.accessor(&weights, 5121, "VEC4", vc);
            o.acc[w]["normalized"] = json!(true);
            attrs["WEIGHTS_0"] = json!(w);
        }
        let mut prim = json!({"attributes": attrs, "indices": o.accessor(idx, if isize == 2 { 5123 } else { 5125 }, "SCALAR", ic)});
        if material != u32::MAX {
            if material as usize >= mat_count { return err("material fuera de rango"); }
            prim["material"] = json!(material);
        }
        // COLR del mesh actual: el primero antes del siguiente MESH.
        if let Some(col) = chunks[k + 1..].iter().take_while(|c| c.id != *b"MESH").find(|c| c.id == *b"COLR") {
            if col.flags != COLR_RGBA8 || col.data.len() != vc * 4 { return err("COLR inválido"); }
            let a = o.accessor(&col.data, 5121, "VEC4", vc);
            o.acc[a]["normalized"] = json!(true);
            prim["attributes"]["COLOR_0"] = json!(a);
        }
        let mut names = Vec::new();
        if let Some(m) = chunks.get(k + 1).filter(|c| c.id == *b"MORF") {
            let mut m = Cur(&m.data);
            let count = m.u32()?;
            if count > 1024 { return err("demasiados morphs"); }
            let mut targets = Vec::new();
            for _ in 0..count {
                names.push(m.text()?);
                let (n, scale) = (m.u32()?, m.f32()?);
                let (mut dp, mut dn) = (vec![[0f32; 3]; vc], vec![[0f32; 3]; vc]);
                for _ in 0..n {
                    let v = m.u32()? as usize;
                    let d = m.take(10)?;
                    if v >= vc { return err("morph fuera de rango"); }
                    dp[v] = std::array::from_fn(|a| i16::from_le_bytes([d[a * 2], d[a * 2 + 1]]) as f32 / 32767.0 * scale);
                    dn[v] = std::array::from_fn(|a| d[6 + a] as i8 as f32 / 127.0 * 2.0);
                }
                targets.push(json!({"POSITION": o.positions(&dp), "NORMAL": o.floats(&dn)}));
            }
            prim["targets"] = json!(targets);
        }
        // Sin GRUP (archivos anteriores) cada primitiva es su propio mesh.
        let group = if group_names.is_empty() { prims.len() } else { c.flags as usize };
        prims.push((group, prim, names));
    }

    let mut meshes = Vec::new();
    for g in prims.chunk_by(|a, b| a.0 == b.0) {
        let name = group_names.get(g[0].0).cloned().unwrap_or_else(|| format!("mesh{}", meshes.len()));
        let mut mesh = json!({"name": name, "primitives": g.iter().map(|p| p.1.clone()).collect::<Vec<_>>()});
        if !g[0].2.is_empty() { mesh["extras"] = json!({"targetNames": g[0].2}); }
        let mut node = json!({"name": name, "mesh": meshes.len()});
        if nb > 0 { node["skin"] = json!(0); }
        roots.push(nodes.len());
        nodes.push(node);
        meshes.push(mesh);
    }

    let (mut images, mut textures) = (Vec::new(), Vec::new());
    for c in chunks.iter().filter(|c| c.id == *b"TEX ") {
        let (mime, data) = match c.flags {
            1 => ("image/png", c.data.clone()),
            2 => ("image/jpeg", c.data.clone()),
            3 => ("image/png", ktx2_to_png(&c.data)?),
            _ => return err("textura desconocida"),
        };
        textures.push(json!({"source": images.len()}));
        images.push(json!({"bufferView": o.view(&data), "mimeType": mime}));
    }

    let mut materials = Vec::new();
    let mut unlit_used = false;
    for m in mat_data.chunks_exact(64) {
        let mut c = Cur(m);
        let base = c.f32s::<4>()?;
        let (metal, rough) = (c.f32()?, c.f32()?);
        let emissive = c.f32s::<3>()?;
        let cutoff = c.f32()?;
        let mut tex = [const { None::<Value> }; 5];
        for t in &mut tex {
            let i = c.u32()?;
            if i != u32::MAX {
                if i as usize >= images.len() { return err("textura fuera de rango"); }
                *t = Some(json!({"index": i}));
            }
        }
        let flags = c.take(3)?;
        let mut pbr = json!({"baseColorFactor": base, "metallicFactor": metal, "roughnessFactor": rough});
        let [bc, mr, nm, ao, em] = tex;
        if let Some(t) = bc { pbr["baseColorTexture"] = t; }
        if let Some(t) = mr { pbr["metallicRoughnessTexture"] = t; }
        let mode = ["OPAQUE", "MASK", "BLEND"].get((flags[0] as usize).wrapping_sub(1)).ok_or(Error("alpha inválido".into()))?;
        let mut mat = json!({"pbrMetallicRoughness": pbr, "emissiveFactor": emissive, "alphaMode": mode, "doubleSided": flags[1] != 0});
        if let Some(t) = nm { mat["normalTexture"] = t; }
        if let Some(t) = ao { mat["occlusionTexture"] = t; }
        if let Some(t) = em { mat["emissiveTexture"] = t; }
        if flags[0] == 2 { mat["alphaCutoff"] = json!(cutoff); }
        if flags[2] != 0 {
            unlit_used = true;
            mat["extensions"] = json!({"KHR_materials_unlit": {}});
        }
        materials.push(mat);
    }

    let mut animations = Vec::new();
    for c in chunks.iter().filter(|c| c.id == *b"ANIM") {
        let a = crate::anim::parse(&c.data, nb)?;
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for t in &a.tracks {
            let input = o.floats(&t.times.iter().map(|&x| [x]).collect::<Vec<_>>());
            o.acc[input]["min"] = json!([t.times[0]]);
            o.acc[input]["max"] = json!([t.times[t.times.len() - 1]]);
            let output = if t.path == 1 {
                let b: Vec<u8> = t.values.iter().flatten().flat_map(|&v| crate::vertex::snorm16(v).to_le_bytes()).collect();
                let i = o.accessor(&b, 5122, "VEC4", t.values.len());
                o.acc[i]["normalized"] = json!(true);
                i
            } else {
                o.floats(&t.values.iter().map(|v| [v[0], v[1], v[2]]).collect::<Vec<_>>())
            };
            channels.push(json!({"sampler": samplers.len(), "target": {"node": t.bone, "path": (["translation", "rotation", "scale"][t.path as usize])}}));
            samplers.push(json!({"input": input, "output": output, "interpolation": if t.step { "STEP" } else { "LINEAR" }}));
        }
        animations.push(json!({"name": a.name, "samplers": samplers, "channels": channels}));
    }

    o.bin.resize(o.bin.len().next_multiple_of(4), 0);
    let mut doc = json!({"asset": {"version": "2.0", "generator": "hmf"}, "scene": 0, "scenes": [{"nodes": roots}],
        "nodes": nodes, "buffers": [{"byteLength": o.bin.len()}], "bufferViews": o.views, "accessors": o.acc});
    // glTF prohíbe arreglos vacíos.
    for (k, v) in [("meshes", meshes), ("materials", materials), ("images", images), ("textures", textures), ("animations", animations)] {
        if !v.is_empty() { doc[k] = json!(v); }
    }
    if !skins.is_null() { doc["skins"] = skins; }
    if unlit_used { doc["extensionsUsed"] = json!(["KHR_materials_unlit"]); }
    Ok((doc, o.bin))
}

pub fn to_glb(chunks: &[Chunk]) -> Result<Vec<u8>> {
    let (doc, bin) = to_gltf(chunks)?;
    let mut js = serde_json::to_vec(&doc).map_err(|e| Error(e.to_string()))?;
    js.resize(js.len().next_multiple_of(4), b' ');
    let total = u32::try_from(28 + js.len() + bin.len()).map_err(|_| Error("GLB demasiado grande".into()))?;
    let mut out = b"glTF".to_vec();
    for v in [2, total, js.len() as u32] { out.extend(v.to_le_bytes()); }
    out.extend(b"JSON");
    out.extend(js);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    Ok(out)
}
