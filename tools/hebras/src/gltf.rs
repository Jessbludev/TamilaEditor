//! glTF 2.0 / GLB y VRM 1.0.
//! La malla de cintas es un LOD. El groom canónico viaja en `SF_hair_groom`.

use crate::eval::{self, RibbonMesh};
use crate::format;
use crate::groom::Groom;
use crate::json::{self, Json};
use crate::math::Vec3;
use crate::scalp::{Scalp, Tri};
use std::path::{Path, PathBuf};

pub struct Source {
    pub doc: Json,
    pub bin: Vec<u8>,
}

pub fn load_source(path: &Path) -> Result<Source, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() >= 4 && &bytes[0..4] == b"glTF" {
        return parse_glb(&bytes);
    }
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let doc = json::parse(&text)?;
    let bin = load_buffer0(&doc, path.parent().unwrap_or(Path::new(".")))?;
    Ok(Source { doc, bin })
}

pub fn scalp_from(doc: &Json, bin: &[u8], hint: Option<&str>) -> Result<Scalp, String> {
    if doc.pointer(&["extensionsRequired"]).and_then(|v| v.as_array()).is_some_and(|a| {
        a.iter().any(|x| x.as_str() == Some("KHR_draco_mesh_compression"))
    }) {
        return Err(
            "malla comprimida con Draco: exporta el GLB sin compresión para poder leer el cuero"
                .into(),
        );
    }
    let meshes = collect_meshes(doc, bin)?;
    if meshes.is_empty() {
        return Err("el archivo no tiene mallas con posición".into());
    }
    let chosen = if let Some(hint) = hint {
        let h = hint.to_lowercase();
        meshes
            .iter()
            .position(|m| m.name.to_lowercase().contains(&h))
            .ok_or_else(|| format!("ninguna malla coincide con «{hint}»"))?
    } else {
        pick_scalp_mesh(&meshes)
    };
    let mesh = &meshes[chosen];
    let mut keep = Vec::new();
    let (ymin, ymax) = mesh_y(mesh);
    let height = (ymax - ymin).max(1e-4);
    for t in &mesh.tris {
        let c = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
        let n = (t.vn[0] + t.vn[1] + t.vn[2]).normalized();
        let upper = c.y > ymin + height * 0.58;
        let upfacing = n.y > 0.15;
        if hint.is_some() || (upper && upfacing) || mesh.tris.len() < 80 {
            if let Some(tri) = Tri::from_positions(t.p, t.vn) {
                keep.push(tri);
            }
        }
    }
    if keep.len() < 8 {
        keep.clear();
        for t in &mesh.tris {
            if let Some(tri) = Tri::from_positions(t.p, t.vn) {
                keep.push(tri);
            }
        }
    }
    if keep.is_empty() {
        return Err("el cuero cabelludo quedó sin triángulos".into());
    }
    Ok(Scalp::from_tris(keep, None))
}

pub struct ExportOpts {
    pub ribbons: usize,
    pub segments: usize,
    pub springs: bool,
    pub include_scalp: bool,
}

pub fn export_glb(groom: &Groom, source: Option<&Source>, opts: &ExportOpts) -> Result<Vec<u8>, String> {
    let mut doc = if let Some(src) = source {
        if src.doc.get("buffers").and_then(|b| b.as_array()).map(|a| a.len()).unwrap_or(0) > 1 {
            return Err("solo se admite un buffer (GLB típico de VRM).".into());
        }
        src.doc.clone()
    } else {
        fresh_doc()
    };
    let mut bin = source.map(|s| s.bin.clone()).unwrap_or_default();
    ensure_skeletons(&mut doc);
    // El pelo cuelga de la cabeza. Sin origen se crea el hueso; con origen se usa el suyo.
    let head = match source {
        Some(_) => find_head(&doc).map(|n| Head { node: n, created: false }),
        None => {
            let mut node = Json::object();
            node.insert("name", json::str_j("head"));
            let n = push_node(&mut doc, node);
            push_scene_node(&mut doc, n);
            Some(Head { node: n, created: true })
        }
    };
    let ribbons = eval::build_ribbons(groom, opts.ribbons.max(1), opts.segments.max(2));
    let groom_blob = format::write_groom(groom);
    append_hair(&mut doc, &mut bin, groom, &ribbons, &groom_blob, opts, head)?;
    let json = json::to_string(&doc);
    Ok(pack_glb(&json, &bin))
}

fn fresh_doc() -> Json {
    let mut doc = Json::object();
    let mut asset = Json::object();
    asset.insert("version", json::str_j("2.0"));
    asset.insert("generator", json::str_j("Hebras 1.0"));
    doc.insert("asset", asset);
    doc.insert("scene", json::num_i(0));
    let mut scene = Json::object();
    scene.insert("name", json::str_j("Hebras"));
    scene.insert("nodes", Json::array());
    let mut scenes = Json::array();
    scenes.push(scene);
    doc.insert("scenes", scenes);
    doc.insert("nodes", Json::array());
    doc.insert("meshes", Json::array());
    doc.insert("materials", Json::array());
    doc.insert("buffers", Json::array());
    doc.insert("bufferViews", Json::array());
    doc.insert("accessors", Json::array());
    doc.insert("skins", Json::array());
    doc.insert("extensionsUsed", Json::array());
    doc.insert("extensions", Json::object());
    doc
}

fn ensure_skeletons(doc: &mut Json) {
    for key in ["scenes", "nodes", "meshes", "materials", "buffers", "bufferViews", "accessors"] {
        if doc.get(key).is_none() {
            doc.insert(key, Json::array());
        }
    }
    if doc.get("scene").is_none() {
        doc.insert("scene", json::num_i(0));
    }
    if doc.get("scenes").and_then(|s| s.as_array()).is_some_and(|a| a.is_empty()) {
        let mut scene = Json::object();
        scene.insert("nodes", Json::array());
        doc.get_mut("scenes").unwrap().push(scene);
    }
    if doc.get("buffers").and_then(|b| b.as_array()).is_some_and(|a| a.is_empty()) {
        let mut b = Json::object();
        b.insert("byteLength", json::num_i(0));
        doc.get_mut("buffers").unwrap().push(b);
    }
    if doc.get("extensions").is_none() {
        doc.insert("extensions", Json::object());
    }
    if doc.get("extensionsUsed").is_none() {
        doc.insert("extensionsUsed", Json::array());
    }
    if doc.get("skins").is_none() {
        doc.insert("skins", Json::array());
    }
}

fn append_hair(
    doc: &mut Json,
    bin: &mut Vec<u8>,
    groom: &Groom,
    ribbons: &RibbonMesh,
    groom_blob: &[u8],
    opts: &ExportOpts,
    head: Option<Head>,
) -> Result<(), String> {
    use_extension(doc, "KHR_materials_anisotropy");
    use_extension(doc, "SF_hair_groom");
    if opts.springs {
        use_extension(doc, "VRMC_springBone");
    }

    let hair_mat = push_material(
        doc,
        "Hebras PBR",
        [1.0, 1.0, 1.0, 1.0],
        0.06,
        0.4,
        true,
        true,
    );
    let mut scalp_mat = None;
    if opts.include_scalp {
        scalp_mat = Some(push_material(
            doc,
            "Hebras Cuero",
            [0.22, 0.17, 0.14, 1.0],
            0.0,
            0.84,
            false,
            false,
        ));
    }

    let groom_view = push_view(doc, bin, groom_blob, None);

    if let Some(mat) = scalp_mat {
        let mesh = push_scalp_mesh(doc, bin, groom, mat);
        let mut node = Json::object();
        node.insert("name", json::str_j("HebrasCuero"));
        node.insert("mesh", json::num_i(mesh as i64));
        let idx = push_node(doc, node);
        attach(doc, head, idx)?;
    }

    let (joint_nodes, chains_world) = if opts.springs {
        let built = push_spring_rig(doc, ribbons, head)?;
        (Some(built.0), Some(built.1))
    } else {
        (None, None)
    };

    let mesh = push_ribbon_mesh(doc, bin, ribbons, hair_mat, joint_nodes.is_some())?;
    let mut node = Json::object();
    node.insert("name", json::str_j("HebrasCintas"));
    node.insert("mesh", json::num_i(mesh as i64));
    if let Some(joints) = &joint_nodes {
        let skin = push_skin(doc, bin, joints, &chains_world.unwrap())?;
        node.insert("skin", json::num_i(skin as i64));
        // Un mesh con skin va en la raíz: glTF ignora la jerarquía de su nodo.
        let idx = push_node(doc, node);
        push_scene_node(doc, idx);
    } else {
        let idx = push_node(doc, node);
        attach(doc, head, idx)?;
    }
    // Cabeza creada aquí: debe ser joint de algún skin para existir como hueso.
    if let Some(h) = head.filter(|h| h.created) {
        add_head_joint(doc, h.node);
    }

    let mut ext = Json::object();
    ext.insert("version", json::str_j("1.0"));
    ext.insert("bufferView", json::num_i(groom_view as i64));
    ext.insert("strands", json::num_i(groom.instances.len() as i64));
    ext.insert("guides", json::num_i(groom.guides.len() as i64));
    ext.insert("clumps", json::num_i(groom.clumps.len() as i64));
    ext.insert("controlPoints", json::num_i(6));
    ext.insert("bytesPerStrand", json::num_i(32));
    ext.insert(
        "simulation",
        json::str_j("guides-only; clumps share phase; strands are interpolated"),
    );
    doc.get_mut("extensions").unwrap().insert("SF_hair_groom", ext);

    if let Some(buf0) = doc.get_mut("buffers").and_then(|b| b.as_array_mut()).and_then(|a| a.get_mut(0))
    {
        buf0.insert("byteLength", json::num_i(bin.len() as i64));
        if let Json::Obj(o) = buf0 {
            o.retain(|(k, _)| k != "uri");
        }
    }
    Ok(())
}

fn push_material(
    doc: &mut Json,
    name: &str,
    color: [f32; 4],
    metallic: f32,
    roughness: f32,
    double_sided: bool,
    anisotropy: bool,
) -> usize {
    let mut pbr = Json::object();
    pbr.insert(
        "baseColorFactor",
        Json::Arr(color.into_iter().map(|c| jf(c)).collect()),
    );
    pbr.insert("metallicFactor", jf(metallic));
    pbr.insert("roughnessFactor", jf(roughness));
    let mut mat = Json::object();
    mat.insert("name", json::str_j(name));
    mat.insert("pbrMetallicRoughness", pbr);
    mat.insert("doubleSided", Json::Bool(double_sided));
    if anisotropy {
        let mut an = Json::object();
        an.insert("anisotropyStrength", jf(0.82));
        an.insert("anisotropyRotation", jf(0.0));
        let mut ex = Json::object();
        ex.insert("KHR_materials_anisotropy", an);
        mat.insert("extensions", ex);
    }
    let materials = doc.get_mut("materials").unwrap().as_array_mut().unwrap();
    let idx = materials.len();
    materials.push(mat);
    idx
}

fn push_scalp_mesh(doc: &mut Json, bin: &mut Vec<u8>, groom: &Groom, material: usize) -> usize {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for t in &groom.scalp.tris {
        let base = (positions.len() / 3) as u32;
        for k in 0..3 {
            positions.extend_from_slice(&[t.p[k].x, t.p[k].y, t.p[k].z]);
            normals.extend_from_slice(&[t.vn[k].x, t.vn[k].y, t.vn[k].z]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    let (p, n, _, _, _, _, i, _) = push_geometry(doc, bin, &positions, &normals, None, None, None, None, &indices);
    let mut prim = Json::object();
    let mut attrs = Json::object();
    attrs.insert("POSITION", json::num_i(p as i64));
    attrs.insert("NORMAL", json::num_i(n as i64));
    prim.insert("attributes", attrs);
    prim.insert("indices", json::num_i(i as i64));
    prim.insert("material", json::num_i(material as i64));
    prim.insert("mode", json::num_i(4));
    finish_mesh(doc, "HebrasCuero", prim)
}

fn push_ribbon_mesh(
    doc: &mut Json,
    bin: &mut Vec<u8>,
    mesh: &RibbonMesh,
    material: usize,
    skinned: bool,
) -> Result<usize, String> {
    if mesh.positions.is_empty() {
        return Err("no hay cintas para exportar".into());
    }
    let mut positions = Vec::with_capacity(mesh.positions.len() * 3);
    let mut normals = Vec::with_capacity(mesh.normals.len() * 3);
    let mut uvs = Vec::with_capacity(mesh.uvs.len() * 2);
    let mut colors = Vec::with_capacity(mesh.colors.len() * 4);
    let mut tangents = Vec::with_capacity(mesh.tangents.len() * 4);
    let mut joints = Vec::with_capacity(mesh.joints.len() * 4);
    let mut weights = Vec::with_capacity(mesh.weights.len() * 4);
    for p in &mesh.positions {
        positions.extend_from_slice(p);
    }
    for n in &mesh.normals {
        normals.extend_from_slice(n);
    }
    for u in &mesh.uvs {
        uvs.extend_from_slice(u);
    }
    for c in &mesh.colors {
        colors.extend_from_slice(c);
    }
    for t in &mesh.tangents {
        tangents.extend_from_slice(t);
    }
    for j in &mesh.joints {
        joints.extend_from_slice(j);
    }
    for w in &mesh.weights {
        weights.extend_from_slice(w);
    }
    let joints_ref = if skinned { Some(joints.as_slice()) } else { None };
    let weights_ref = if skinned { Some(weights.as_slice()) } else { None };
    let (p, n, uv, col, tan, skin, i, _) = push_geometry(
        doc,
        bin,
        &positions,
        &normals,
        Some(&uvs),
        Some(&colors),
        Some(&tangents),
        if skinned {
            Some((joints_ref.unwrap(), weights_ref.unwrap()))
        } else {
            None
        },
        &mesh.indices,
    );
    let _ = (skin, tan);
    let mut prim = Json::object();
    let mut attrs = Json::object();
    attrs.insert("POSITION", json::num_i(p as i64));
    attrs.insert("NORMAL", json::num_i(n as i64));
    if let Some(uv) = uv {
        attrs.insert("TEXCOORD_0", json::num_i(uv as i64));
    }
    if let Some(col) = col {
        attrs.insert("COLOR_0", json::num_i(col as i64));
    }
    if let Some(tan) = tan {
        attrs.insert("TANGENT", json::num_i(tan as i64));
    }
    if let Some((j, w)) = skin {
        attrs.insert("JOINTS_0", json::num_i(j as i64));
        attrs.insert("WEIGHTS_0", json::num_i(w as i64));
    }
    prim.insert("attributes", attrs);
    prim.insert("indices", json::num_i(i as i64));
    prim.insert("material", json::num_i(material as i64));
    prim.insert("mode", json::num_i(4));
    let mut extras = Json::object();
    extras.insert("hebrasLod", json::str_j("ribbons"));
    prim.insert("extras", extras);
    Ok(finish_mesh(doc, "HebrasCintas", prim))
}

#[allow(clippy::too_many_arguments)]
fn push_geometry(
    doc: &mut Json,
    bin: &mut Vec<u8>,
    positions: &[f32],
    normals: &[f32],
    uvs: Option<&[f32]>,
    colors: Option<&[u8]>,
    tangents: Option<&[f32]>,
    skin: Option<(&[u16], &[f32])>,
    indices: &[u32],
) -> (usize, usize, Option<usize>, Option<usize>, Option<usize>, Option<(usize, usize)>, usize, ()) {
    let p = push_f32_accessor(doc, bin, positions, 3, true, Some(34962));
    let n = push_f32_accessor(doc, bin, normals, 3, false, Some(34962));
    let uv = uvs.map(|u| push_f32_accessor(doc, bin, u, 2, false, Some(34962)));
    let col = colors.map(|c| push_u8_accessor(doc, bin, c, 4, true));
    let tan = tangents.map(|t| push_f32_accessor(doc, bin, t, 4, false, Some(34962)));
    let skin = skin.map(|(j, w)| {
        (
            push_u16_accessor(doc, bin, j, 4),
            push_f32_accessor(doc, bin, w, 4, false, Some(34962)),
        )
    });
    let i = push_index_accessor(doc, bin, indices);
    (p, n, uv, col, tan, skin, i, ())
}

fn push_spring_rig(doc: &mut Json, ribbons: &RibbonMesh, head: Option<Head>) -> Result<(Vec<usize>, Vec<[Vec3; 4]>), String> {
    let base = doc.get("nodes").and_then(|n| n.as_array()).map(|a| a.len()).unwrap_or(0);
    let mut new_nodes: Vec<Json> = Vec::new();
    let anchor = base;
    let mut anchor_node = Json::object();
    anchor_node.insert("name", json::str_j("HebrasGrupos"));
    anchor_node.insert("children", Json::array());
    new_nodes.push(anchor_node);

    let mut joint_nodes = Vec::new();
    let mut springs = Json::array();
    for (ci, chain) in ribbons.clump_chains.iter().enumerate() {
        let mut parent = anchor;
        let mut prev = chain[0];
        let mut joints = Json::array();
        for k in 0..4 {
            let idx = base + new_nodes.len();
            let local = if k == 0 { chain[0] } else { chain[k] - prev };
            prev = chain[k];
            let mut node = Json::object();
            node.insert("name", json::str_j(&format!("Hebras.g{ci}.h{k}")));
            node.insert(
                "translation",
                Json::Arr(vec![jf(local.x), jf(local.y), jf(local.z)]),
            );
            node.insert("children", Json::array());
            if parent == anchor {
                new_nodes[0]
                    .get_mut("children")
                    .unwrap()
                    .push(json::num_i(idx as i64));
            } else {
                let local_parent = parent - base;
                new_nodes[local_parent]
                    .get_mut("children")
                    .unwrap()
                    .push(json::num_i(idx as i64));
            }
            new_nodes.push(node);
            parent = idx;
            joint_nodes.push(idx);
            let mut joint = Json::object();
            joint.insert("node", json::num_i(idx as i64));
            joint.insert("hitRadius", jf(0.02));
            let stiff = [0.92, 0.48, 0.3, 0.16][k];
            joint.insert("stiffness", jf(stiff));
            joint.insert("gravityPower", jf(if k == 0 { 0.0 } else { 0.14 }));
            joint.insert(
                "gravityDir",
                Json::Arr(vec![jf(0.0), jf(-1.0), jf(0.0)]),
            );
            joint.insert("dragForce", jf(0.45));
            joints.push(joint);
        }
        let mut spring = Json::object();
        spring.insert("name", json::str_j(&format!("grupo-{ci}")));
        spring.insert("joints", joints);
        spring.insert("colliderGroups", Json::array());
        springs.push(spring);
    }
    for n in new_nodes {
        push_node(doc, n);
    }
    attach(doc, head, anchor)?;

    let mut spring_ext = Json::object();
    spring_ext.insert("specVersion", json::str_j("1.0"));
    spring_ext.insert("colliders", Json::array());
    spring_ext.insert("colliderGroups", Json::array());
    spring_ext.insert("springs", springs);
    doc.get_mut("extensions")
        .unwrap()
        .insert("VRMC_springBone", spring_ext);
    Ok((joint_nodes, ribbons.clump_chains.clone()))
}

#[derive(Clone, Copy)]
struct Head {
    node: usize,
    created: bool,
}

/// Hueso de cabeza: el de VRM 1.0 o un joint llamado `head`/`cabeza`.
pub fn find_head(doc: &Json) -> Option<usize> {
    let joints: Vec<usize> = doc
        .get("skins")
        .and_then(|s| s.as_array())?
        .iter()
        .filter_map(|s| s.get("joints").and_then(|j| j.as_array()))
        .flat_map(|a| a.iter().filter_map(|v| v.as_i64()).map(|v| v as usize))
        .collect();
    let vrm = doc
        .pointer(&["extensions", "VRMC_vrm", "humanoid", "humanBones", "head", "node"])
        .and_then(|v| v.as_i64())
        .map(|v| v as usize);
    if let Some(n) = vrm.filter(|n| joints.contains(n)) {
        return Some(n);
    }
    joints.into_iter().find(|&j| {
        let name = doc
            .pointer(&["nodes", &j.to_string(), "name"])
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_lowercase();
        ["head", "cabeza"].iter().any(|s| name == *s || name.ends_with(&format!(":{s}")) || name.ends_with(&format!("_{s}")))
    })
}

fn world_matrix(doc: &Json, node: usize) -> Result<[f32; 16], String> {
    let count = doc.get("nodes").and_then(|n| n.as_array()).map(|a| a.len()).unwrap_or(0);
    let mut world = identity();
    let mut current = node;
    for _ in 0..=count {
        let n = doc.pointer(&["nodes", &current.to_string()]).ok_or("nodo ausente")?;
        world = mul_mat(&node_matrix(n), &world);
        let parent = (0..count).find(|p| {
            doc.pointer(&["nodes", &p.to_string(), "children"])
                .and_then(|c| c.as_array())
                .is_some_and(|c| c.iter().any(|v| v.as_i64() == Some(current as i64)))
        });
        match parent {
            Some(p) => current = p,
            None => return Ok(world),
        }
    }
    Err("jerarquía de nodos con ciclo".into())
}

fn affine_inverse(m: &[f32; 16]) -> Result<[f32; 16], String> {
    let a = Vec3::new(m[0], m[1], m[2]);
    let b = Vec3::new(m[4], m[5], m[6]);
    let c = Vec3::new(m[8], m[9], m[10]);
    let det = a.dot(b.cross(c));
    if det.abs() < 1e-12 {
        return Err("el hueso de la cabeza tiene escala nula".into());
    }
    let rows = [b.cross(c) * (1.0 / det), c.cross(a) * (1.0 / det), a.cross(b) * (1.0 / det)];
    let t = Vec3::new(m[12], m[13], m[14]);
    let mut o = identity();
    for (r, row) in rows.iter().enumerate() {
        o[r] = row.x;
        o[4 + r] = row.y;
        o[8 + r] = row.z;
        o[12 + r] = -row.dot(t);
    }
    Ok(o)
}

/// Cuelga `child` (en espacio de mundo) de la cabeza sin moverlo; sin cabeza, va a la escena.
fn attach(doc: &mut Json, head: Option<Head>, child: usize) -> Result<(), String> {
    let Some(head) = head else {
        push_scene_node(doc, child);
        return Ok(());
    };
    let inverse = affine_inverse(&world_matrix(doc, head.node)?)?;
    let nodes = doc.get_mut("nodes").unwrap().as_array_mut().unwrap();
    if inverse != identity() {
        nodes[child].insert("matrix", Json::Arr(inverse.iter().map(|&v| json::num_f(v as f64)).collect()));
    }
    if nodes[head.node].get("children").is_none() {
        nodes[head.node].insert("children", Json::array());
    }
    nodes[head.node].get_mut("children").unwrap().push(json::num_i(child as i64));
    Ok(())
}

/// Skin de un solo joint sin matrices: bind identidad, la cabeza creada está en el origen.
fn add_head_joint(doc: &mut Json, head: usize) {
    let mut skin = Json::object();
    skin.insert("name", json::str_j("HebrasCabeza"));
    skin.insert("joints", Json::Arr(vec![json::num_i(head as i64)]));
    doc.get_mut("skins").unwrap().as_array_mut().unwrap().push(skin);
}

fn push_skin(
    doc: &mut Json,
    bin: &mut Vec<u8>,
    joints: &[usize],
    chains: &[[Vec3; 4]],
) -> Result<usize, String> {
    let mut ibms = Vec::with_capacity(joints.len() * 16);
    for chain in chains {
        for p in chain {
            // Inversa de una traslación pura. Columna mayor, como glTF.
            ibms.extend_from_slice(&[
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -p.x, -p.y, -p.z, 1.0,
            ]);
        }
    }
    if ibms.len() != joints.len() * 16 {
        return Err("huesos y cadenas no coinciden".into());
    }
    let acc = push_f32_accessor(doc, bin, &ibms, 16, false, None);
    let mut skin = Json::object();
    skin.insert("name", json::str_j("HebrasPiel"));
    skin.insert(
        "joints",
        Json::Arr(joints.iter().map(|j| json::num_i(*j as i64)).collect()),
    );
    skin.insert("inverseBindMatrices", json::num_i(acc as i64));
    let skins = doc.get_mut("skins").unwrap().as_array_mut().unwrap();
    let idx = skins.len();
    skins.push(skin);
    Ok(idx)
}

fn finish_mesh(doc: &mut Json, name: &str, prim: Json) -> usize {
    let mut mesh = Json::object();
    mesh.insert("name", json::str_j(name));
    let mut prims = Json::array();
    prims.push(prim);
    mesh.insert("primitives", prims);
    let meshes = doc.get_mut("meshes").unwrap().as_array_mut().unwrap();
    let idx = meshes.len();
    meshes.push(mesh);
    idx
}

fn push_node(doc: &mut Json, node: Json) -> usize {
    let nodes = doc.get_mut("nodes").unwrap().as_array_mut().unwrap();
    let idx = nodes.len();
    nodes.push(node);
    idx
}

fn push_scene_node(doc: &mut Json, node: usize) {
    let scene_i = doc.get("scene").and_then(|s| s.as_i64()).unwrap_or(0) as usize;
    let scenes = doc.get_mut("scenes").unwrap().as_array_mut().unwrap();
    let scene = scenes.get_mut(scene_i).unwrap();
    if scene.get("nodes").is_none() {
        scene.insert("nodes", Json::array());
    }
    scene
        .get_mut("nodes")
        .unwrap()
        .push(json::num_i(node as i64));
}

fn use_extension(doc: &mut Json, name: &str) {
    let used = doc.get_mut("extensionsUsed").unwrap().as_array_mut().unwrap();
    if !used.iter().any(|v| v.as_str() == Some(name)) {
        used.push(json::str_j(name));
    }
}

fn align(bin: &mut Vec<u8>, n: usize) {
    while bin.len() % n != 0 {
        bin.push(0);
    }
}

fn push_view(doc: &mut Json, bin: &mut Vec<u8>, bytes: &[u8], target: Option<i64>) -> usize {
    align(bin, 4);
    let off = bin.len() as i64;
    bin.extend_from_slice(bytes);
    let mut view = Json::object();
    view.insert("buffer", json::num_i(0));
    view.insert("byteOffset", json::num_i(off));
    view.insert("byteLength", json::num_i(bytes.len() as i64));
    if let Some(t) = target {
        view.insert("target", json::num_i(t));
    }
    let views = doc.get_mut("bufferViews").unwrap().as_array_mut().unwrap();
    let idx = views.len();
    views.push(view);
    idx
}

fn push_f32_accessor(
    doc: &mut Json,
    bin: &mut Vec<u8>,
    data: &[f32],
    components: usize,
    with_minmax: bool,
    target: Option<i64>,
) -> usize {
    let bytes = f32_bytes(data);
    let view = push_view(doc, bin, &bytes, target);
    let count = data.len() / components;
    let mut acc = Json::object();
    acc.insert("bufferView", json::num_i(view as i64));
    acc.insert("componentType", json::num_i(5126));
    acc.insert("count", json::num_i(count as i64));
    acc.insert("type", json::str_j(accessor_type(components)));
    if with_minmax && components == 3 {
        let (mn, mx) = minmax3(data);
        acc.insert("min", Json::Arr(mn.into_iter().map(jf).collect()));
        acc.insert("max", Json::Arr(mx.into_iter().map(jf).collect()));
    }
    push_accessor(doc, acc)
}

fn push_u8_accessor(doc: &mut Json, bin: &mut Vec<u8>, data: &[u8], components: usize, normalized: bool) -> usize {
    let view = push_view(doc, bin, data, Some(34962));
    let mut acc = Json::object();
    acc.insert("bufferView", json::num_i(view as i64));
    acc.insert("componentType", json::num_i(5121));
    acc.insert("count", json::num_i((data.len() / components) as i64));
    acc.insert("type", json::str_j(accessor_type(components)));
    acc.insert("normalized", Json::Bool(normalized));
    push_accessor(doc, acc)
}

fn push_u16_accessor(doc: &mut Json, bin: &mut Vec<u8>, data: &[u16], components: usize) -> usize {
    let mut bytes = Vec::with_capacity(data.len() * 2);
    for v in data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    let view = push_view(doc, bin, &bytes, Some(34962));
    let mut acc = Json::object();
    acc.insert("bufferView", json::num_i(view as i64));
    acc.insert("componentType", json::num_i(5123));
    acc.insert("count", json::num_i((data.len() / components) as i64));
    acc.insert("type", json::str_j(accessor_type(components)));
    push_accessor(doc, acc)
}

fn push_index_accessor(doc: &mut Json, bin: &mut Vec<u8>, indices: &[u32]) -> usize {
    let mut bytes = Vec::with_capacity(indices.len() * 4);
    for v in indices {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    let view = push_view(doc, bin, &bytes, Some(34963));
    let mut acc = Json::object();
    acc.insert("bufferView", json::num_i(view as i64));
    acc.insert("componentType", json::num_i(5125));
    acc.insert("count", json::num_i(indices.len() as i64));
    acc.insert("type", json::str_j("SCALAR"));
    push_accessor(doc, acc)
}

fn push_accessor(doc: &mut Json, acc: Json) -> usize {
    let accs = doc.get_mut("accessors").unwrap().as_array_mut().unwrap();
    let idx = accs.len();
    accs.push(acc);
    idx
}

fn accessor_type(components: usize) -> &'static str {
    match components {
        1 => "SCALAR",
        2 => "VEC2",
        3 => "VEC3",
        4 => "VEC4",
        16 => "MAT4",
        _ => "SCALAR",
    }
}

fn f32_bytes(data: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(data.len() * 4);
    for v in data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes
}

fn minmax3(data: &[f32]) -> ([f32; 3], [f32; 3]) {
    let mut mn = [f32::MAX; 3];
    let mut mx = [f32::MIN; 3];
    for chunk in data.chunks_exact(3) {
        for k in 0..3 {
            mn[k] = mn[k].min(chunk[k]);
            mx[k] = mx[k].max(chunk[k]);
        }
    }
    (mn, mx)
}

fn jf(v: f32) -> Json {
    if !v.is_finite() {
        return json::num_f(0.0);
    }
    let r = (v as f64 * 1.0e6).round() / 1.0e6;
    json::num_f(r)
}

struct MeshDump {
    name: String,
    tris: Vec<Tri>,
}

fn collect_meshes(doc: &Json, bin: &[u8]) -> Result<Vec<MeshDump>, String> {
    let mut out: Vec<MeshDump> = Vec::new();
    let mesh_count = doc.get("meshes").and_then(|m| m.as_array()).map(|a| a.len()).unwrap_or(0);
    for i in 0..mesh_count {
        let name = doc
            .pointer(&["meshes", &i.to_string(), "name"])
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        out.push(MeshDump {
            name,
            tris: Vec::new(),
        });
    }
    let scene = doc.get("scene").and_then(|s| s.as_i64()).unwrap_or(0) as usize;
    let roots: Vec<usize> = doc
        .pointer(&["scenes", &scene.to_string(), "nodes"])
        .and_then(|n| n.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_i64()).map(|v| v as usize).collect())
        .unwrap_or_default();
    let ident = identity();
    if roots.is_empty() {
        // Archivos sin escena: lee las mallas en espacio local.
        for i in 0..mesh_count {
            let dumped = &mut out[i];
            read_mesh_primitives(doc, bin, i, &ident, &mut dumped.tris)?;
        }
    } else {
        for r in roots {
            walk_node(doc, bin, r, &ident, &mut out)?;
        }
    }
    Ok(out)
}

fn walk_node(doc: &Json, bin: &[u8], idx: usize, parent: &[f32; 16], out: &mut [MeshDump]) -> Result<(), String> {
    let node = doc
        .pointer(&["nodes", &idx.to_string()])
        .ok_or_else(|| format!("nodo {idx} ausente"))?;
    let local = node_matrix(node);
    let world = mul_mat(parent, &local);
    if let Some(mesh) = node.get("mesh").and_then(|m| m.as_i64()) {
        let mi = mesh as usize;
        if mi < out.len() {
            let name = node.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if !name.is_empty() && out[mi].name.is_empty() {
                out[mi].name = name.to_string();
            } else if !name.is_empty() && !out[mi].name.to_lowercase().contains(&name.to_lowercase()) {
                out[mi].name = format!("{} {}", out[mi].name, name);
            }
            read_mesh_primitives(doc, bin, mi, &world, &mut out[mi].tris)?;
        }
    }
    if let Some(children) = node.get("children").and_then(|c| c.as_array()) {
        for c in children {
            if let Some(ci) = c.as_i64() {
                walk_node(doc, bin, ci as usize, &world, out)?;
            }
        }
    }
    Ok(())
}

fn read_mesh_primitives(
    doc: &Json,
    bin: &[u8],
    mesh: usize,
    world: &[f32; 16],
    tris: &mut Vec<Tri>,
) -> Result<(), String> {
    let prims = doc
        .pointer(&["meshes", &mesh.to_string(), "primitives"])
        .and_then(|p| p.as_array())
        .ok_or_else(|| format!("malla {mesh} sin primitivas"))?;
    let normal_m = normal_matrix(world);
    for prim in prims {
        if prim
            .pointer(&["extensions", "KHR_draco_mesh_compression"])
            .is_some()
            && prim.pointer(&["attributes", "POSITION"]).is_none()
        {
            return Err("primitiva Draco sin POSITION en claro".into());
        }
        let pos_acc = prim
            .pointer(&["attributes", "POSITION"])
            .and_then(|v| v.as_i64())
            .ok_or("primitiva sin POSITION")? as usize;
        let positions = read_vec3(doc, bin, pos_acc)?;
        let normals = if let Some(n) = prim.pointer(&["attributes", "NORMAL"]).and_then(|v| v.as_i64()) {
            read_vec3(doc, bin, n as usize).unwrap_or_else(|_| vec![Vec3::Y; positions.len()])
        } else {
            vec![Vec3::Y; positions.len()]
        };
        let indices = if let Some(ix) = prim.get("indices").and_then(|v| v.as_i64()) {
            read_indices(doc, bin, ix as usize)?
        } else {
            (0..positions.len() as u32).collect()
        };
        let mode = prim.get("mode").and_then(|m| m.as_i64()).unwrap_or(4);
        if mode != 4 {
            continue;
        }
        for tri in indices.chunks_exact(3) {
            let i0 = tri[0] as usize;
            let i1 = tri[1] as usize;
            let i2 = tri[2] as usize;
            if i0 >= positions.len() || i1 >= positions.len() || i2 >= positions.len() {
                continue;
            }
            let p = [
                mul_point(world, positions[i0]),
                mul_point(world, positions[i1]),
                mul_point(world, positions[i2]),
            ];
            let vn = [
                mul_dir(&normal_m, normals.get(i0).copied().unwrap_or(Vec3::Y)).normalized_or(Vec3::Y),
                mul_dir(&normal_m, normals.get(i1).copied().unwrap_or(Vec3::Y)).normalized_or(Vec3::Y),
                mul_dir(&normal_m, normals.get(i2).copied().unwrap_or(Vec3::Y)).normalized_or(Vec3::Y),
            ];
            if let Some(t) = Tri::from_positions(p, vn) {
                tris.push(t);
            }
        }
    }
    Ok(())
}

fn mesh_y(mesh: &MeshDump) -> (f32, f32) {
    let mut ymin = f32::MAX;
    let mut ymax = f32::MIN;
    for t in &mesh.tris {
        for p in &t.p {
            ymin = ymin.min(p.y);
            ymax = ymax.max(p.y);
        }
    }
    if mesh.tris.is_empty() {
        (0.0, 1.0)
    } else {
        (ymin, ymax)
    }
}

fn pick_scalp_mesh(meshes: &[MeshDump]) -> usize {
    let mut ymin = f32::MAX;
    let mut ymax = f32::MIN;
    for m in meshes {
        for t in &m.tris {
            for p in &t.p {
                ymin = ymin.min(p.y);
                ymax = ymax.max(p.y);
            }
        }
    }
    let height = (ymax - ymin).max(1e-4);
    let mut best = 0usize;
    let mut best_score = -1.0_f32;
    for (i, m) in meshes.iter().enumerate() {
        let mut score = 0.0;
        let lname = m.name.to_lowercase();
        if lname.contains("head") || lname.contains("scalp") || lname.contains("hair") || lname.contains("cabeza")
        {
            score += 10.0;
        }
        for t in &m.tris {
            let c = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
            let n = (t.vn[0] + t.vn[1] + t.vn[2]).normalized();
            if c.y > ymin + height * 0.62 && n.y > 0.2 {
                score += t.area;
            }
        }
        if score > best_score {
            best_score = score;
            best = i;
        }
    }
    best
}

fn read_vec3(doc: &Json, bin: &[u8], accessor: usize) -> Result<Vec<Vec3>, String> {
    let floats = read_accessor_f32(doc, bin, accessor)?;
    if floats.len() % 3 != 0 {
        return Err("POSITION no es VEC3".into());
    }
    Ok(floats
        .chunks_exact(3)
        .map(|c| Vec3::new(c[0], c[1], c[2]))
        .collect())
}

fn read_indices(doc: &Json, bin: &[u8], accessor: usize) -> Result<Vec<u32>, String> {
    let acc = doc
        .pointer(&["accessors", &accessor.to_string()])
        .ok_or("accessor ausente")?;
    let ctype = acc.get("componentType").and_then(|c| c.as_i64()).unwrap_or(5125);
    let count = acc.get("count").and_then(|c| c.as_i64()).unwrap_or(0) as usize;
    let (bytes, stride_or) = accessor_bytes(doc, bin, acc)?;
    let comp = match ctype {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        _ => return Err(format!("índice componentType {ctype} no soportado")),
    };
    let stride = stride_or.unwrap_or(comp);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = i * stride;
        if o + comp > bytes.len() {
            break;
        }
        let v = match ctype {
            5121 => bytes[o] as u32,
            5123 => u16::from_le_bytes(bytes[o..o + 2].try_into().unwrap()) as u32,
            _ => u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()),
        };
        out.push(v);
    }
    Ok(out)
}

fn read_accessor_f32(doc: &Json, bin: &[u8], accessor: usize) -> Result<Vec<f32>, String> {
    let acc = doc
        .pointer(&["accessors", &accessor.to_string()])
        .ok_or("accessor ausente")?;
    let ctype = acc.get("componentType").and_then(|c| c.as_i64()).unwrap_or(5126);
    let count = acc.get("count").and_then(|c| c.as_i64()).unwrap_or(0) as usize;
    let comps = match acc.get("type").and_then(|t| t.as_str()).unwrap_or("VEC3") {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        other => return Err(format!("tipo accessor {other}")),
    };
    let normalized = acc.get("normalized").and_then(|n| n.as_bool()).unwrap_or(false);
    let (bytes, stride_or) = accessor_bytes(doc, bin, acc)?;
    let comp_size = match ctype {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return Err(format!("componentType {ctype}")),
    };
    let stride = stride_or.unwrap_or(comp_size * comps);
    let mut out = Vec::with_capacity(count * comps);
    for i in 0..count {
        let base = i * stride;
        for c in 0..comps {
            let o = base + c * comp_size;
            if o + comp_size > bytes.len() {
                out.push(0.0);
                continue;
            }
            let v = match ctype {
                5126 => f32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()),
                5121 => {
                    let u = bytes[o] as f32;
                    if normalized { u / 255.0 } else { u }
                }
                5123 => {
                    let u = u16::from_le_bytes(bytes[o..o + 2].try_into().unwrap()) as f32;
                    if normalized { u / 65535.0 } else { u }
                }
                5125 => u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap()) as f32,
                _ => 0.0,
            };
            out.push(v);
        }
    }
    Ok(out)
}

fn accessor_bytes<'a>(doc: &'a Json, bin: &'a [u8], acc: &'a Json) -> Result<(&'a [u8], Option<usize>), String> {
    let view_i = acc.get("bufferView").and_then(|v| v.as_i64()).ok_or("accessor sin bufferView")? as usize;
    let view = doc
        .pointer(&["bufferViews", &view_i.to_string()])
        .ok_or("bufferView ausente")?;
    let buffer = view.get("buffer").and_then(|b| b.as_i64()).unwrap_or(0);
    if buffer != 0 {
        return Err("solo se lee el buffer 0".into());
    }
    let view_off = view.get("byteOffset").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
    let view_len = view.get("byteLength").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
    let acc_off = acc.get("byteOffset").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
    let start = view_off + acc_off;
    let end = (view_off + view_len).min(bin.len());
    if start > bin.len() || start > end {
        return Err("bufferView fuera del binario".into());
    }
    let stride = view.get("byteStride").and_then(|v| v.as_i64()).map(|v| v as usize);
    Ok((&bin[start..end], stride))
}

fn node_matrix(node: &Json) -> [f32; 16] {
    if let Some(arr) = node.get("matrix").and_then(|m| m.as_array()) {
        if arr.len() == 16 {
            let mut m = [0.0; 16];
            for (i, v) in arr.iter().enumerate() {
                m[i] = v.as_f64().unwrap_or(0.0) as f32;
            }
            return m;
        }
    }
    let t = read_vec3_json(node.get("translation")).unwrap_or(Vec3::ZERO);
    let r = read_quat(node.get("rotation")).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let s = read_vec3_json(node.get("scale")).unwrap_or(Vec3::new(1.0, 1.0, 1.0));
    trs(t, r, s)
}

fn read_vec3_json(v: Option<&Json>) -> Option<Vec3> {
    let a = v?.as_array()?;
    if a.len() < 3 {
        return None;
    }
    Some(Vec3::new(
        a[0].as_f64()? as f32,
        a[1].as_f64()? as f32,
        a[2].as_f64()? as f32,
    ))
}

fn read_quat(v: Option<&Json>) -> Option<[f32; 4]> {
    let a = v?.as_array()?;
    if a.len() < 4 {
        return None;
    }
    Some([
        a[0].as_f64()? as f32,
        a[1].as_f64()? as f32,
        a[2].as_f64()? as f32,
        a[3].as_f64()? as f32,
    ])
}

fn identity() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

fn trs(t: Vec3, q: [f32; 4], s: Vec3) -> [f32; 16] {
    let [x, y, z, w] = q;
    let x2 = x + x;
    let y2 = y + y;
    let z2 = z + z;
    let xx = x * x2;
    let xy = x * y2;
    let xz = x * z2;
    let yy = y * y2;
    let yz = y * z2;
    let zz = z * z2;
    let wx = w * x2;
    let wy = w * y2;
    let wz = w * z2;
    [
        (1.0 - (yy + zz)) * s.x,
        (xy + wz) * s.x,
        (xz - wy) * s.x,
        0.0,
        (xy - wz) * s.y,
        (1.0 - (xx + zz)) * s.y,
        (yz + wx) * s.y,
        0.0,
        (xz + wy) * s.z,
        (yz - wx) * s.z,
        (1.0 - (xx + yy)) * s.z,
        0.0,
        t.x,
        t.y,
        t.z,
        1.0,
    ]
}

fn mul_mat(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut o = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            o[c * 4 + r] = a[r] * b[c * 4]
                + a[4 + r] * b[c * 4 + 1]
                + a[8 + r] * b[c * 4 + 2]
                + a[12 + r] * b[c * 4 + 3];
        }
    }
    o
}

fn mul_point(m: &[f32; 16], p: Vec3) -> Vec3 {
    let x = m[0] * p.x + m[4] * p.y + m[8] * p.z + m[12];
    let y = m[1] * p.x + m[5] * p.y + m[9] * p.z + m[13];
    let z = m[2] * p.x + m[6] * p.y + m[10] * p.z + m[14];
    let w = m[3] * p.x + m[7] * p.y + m[11] * p.z + m[15];
    let inv = if w.abs() > 1e-8 { 1.0 / w } else { 1.0 };
    Vec3::new(x * inv, y * inv, z * inv)
}

fn mul_dir(m: &[f32; 9], d: Vec3) -> Vec3 {
    Vec3::new(
        m[0] * d.x + m[3] * d.y + m[6] * d.z,
        m[1] * d.x + m[4] * d.y + m[7] * d.z,
        m[2] * d.x + m[5] * d.y + m[8] * d.z,
    )
}

fn normal_matrix(m: &[f32; 16]) -> [f32; 9] {
    let r0 = Vec3::new(m[0], m[4], m[8]);
    let r1 = Vec3::new(m[1], m[5], m[9]);
    let r2 = Vec3::new(m[2], m[6], m[10]);
    let det = r0.dot(r1.cross(r2));
    if det.abs() < 1e-10 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    let inv_det = 1.0 / det;
    // (M^{-1})^T = cofactores / det. Columna mayor.
    let n00 = (r1.y * r2.z - r1.z * r2.y) * inv_det;
    let n01 = (r0.z * r2.y - r0.y * r2.z) * inv_det;
    let n02 = (r0.y * r1.z - r0.z * r1.y) * inv_det;
    let n10 = (r1.z * r2.x - r1.x * r2.z) * inv_det;
    let n11 = (r0.x * r2.z - r0.z * r2.x) * inv_det;
    let n12 = (r0.z * r1.x - r0.x * r1.z) * inv_det;
    let n20 = (r1.x * r2.y - r1.y * r2.x) * inv_det;
    let n21 = (r0.y * r2.x - r0.x * r2.y) * inv_det;
    let n22 = (r0.x * r1.y - r0.y * r1.x) * inv_det;
    [n00, n10, n20, n01, n11, n21, n02, n12, n22]
}

fn parse_glb(bytes: &[u8]) -> Result<Source, String> {
    if bytes.len() < 20 {
        return Err("GLB truncado".into());
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if magic != 0x46546C67 {
        return Err("no es GLB".into());
    }
    if version != 2 {
        return Err(format!("GLB versión {version}"));
    }
    let mut off = 12usize;
    let mut json_text = None;
    let mut bin = Vec::new();
    let limit = length.min(bytes.len());
    while off + 8 <= limit {
        let len = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let ty = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
        let start = off + 8;
        let end = start + len;
        if end > bytes.len() {
            return Err("chunk GLB fuera de rango".into());
        }
        if ty == 0x4E4F534A {
            json_text = Some(std::str::from_utf8(&bytes[start..end]).map_err(|e| e.to_string())?);
        } else if ty == 0x004E4942 {
            bin = bytes[start..end].to_vec();
        }
        off = end;
    }
    let doc = json::parse(json_text.ok_or("GLB sin JSON")?)?;
    Ok(Source { doc, bin })
}

fn pack_glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut json_bytes = json.as_bytes().to_vec();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let mut bin_bytes = bin.to_vec();
    while bin_bytes.len() % 4 != 0 {
        bin_bytes.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&0x46546C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&bin_bytes);
    out
}

fn load_buffer0(doc: &Json, dir: &Path) -> Result<Vec<u8>, String> {
    let buf = doc
        .pointer(&["buffers", "0"])
        .ok_or("glTF sin buffers[0]")?;
    let declared = buf.get("byteLength").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
    if let Some(uri) = buf.get("uri").and_then(|u| u.as_str()) {
        if let Some(rest) = uri.strip_prefix("data:") {
            let b64 = rest.split(',').nth(1).ok_or("data URI sin payload")?;
            let data = b64_decode(b64)?;
            return Ok(data);
        }
        let path = dir.join(uri);
        let data = std::fs::read(&path).map_err(|_| format!("no pude leer {}", path.display()))?;
        let _ = declared;
        return Ok(data);
    }
    let _ = declared;
    Err("buffer 0 sin URI: usa GLB".into())
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("base64 inválido".into()),
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            break;
        }
        let b0 = val(bytes[i])?;
        let b1 = val(*bytes.get(i + 1).unwrap_or(&b'A'))?;
        let third = bytes.get(i + 2).copied();
        let fourth = bytes.get(i + 3).copied();
        out.push((b0 << 2) | (b1 >> 4));
        if third.is_none() || third == Some(b'=') {
            break;
        }
        let b2 = val(third.unwrap())?;
        out.push((b1 << 4) | (b2 >> 2));
        if fourth.is_none() || fourth == Some(b'=') {
            break;
        }
        let b3 = val(fourth.unwrap())?;
        out.push((b2 << 6) | b3);
        i += 4;
    }
    Ok(out)
}

pub fn load_source_from_bytes(bytes: &[u8]) -> Result<Source, String> {
    parse_glb(bytes)
}

pub fn fresh_for_test() -> Json {
    fresh_doc()
}

pub fn has_vrm(doc: &Json) -> bool {
    doc.pointer(&["extensions", "VRMC_vrm"]).is_some()
}

#[allow(dead_code)]
pub fn source_dir_hint(path: &Path) -> PathBuf {
    path.to_path_buf()
}
