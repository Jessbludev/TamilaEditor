//! Hebras — groom por guías.
//!
//! Se simulan cientos de curvas. Las hebras (miles o millones) son registros
//! de 32 bytes que se interpolan. La malla y el PBR, si existen, son un LOD.

pub mod deform;
pub mod eval;
pub mod format;
pub mod gltf;
pub mod groom;
pub mod json;
pub mod math;
pub mod parity;
#[cfg(unix)]
pub mod mmap;
pub mod scalp;

pub use deform::{deform_guides, Deform};
pub use math::parity_vectors;
pub use groom::{generate, footprint, Groom, GroomParams, Instance, INSTANCE_BYTES};
pub use scalp::ellipsoid_scalp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{build_ribbons, clump_tip_delta, eval_strand, MAX_SEGMENTS};
    use crate::math::Vec3;
    use crate::scalp::plane_scalp;
    use std::time::Instant;

    fn head(strands: u32) -> Groom {
        let scalp = ellipsoid_scalp(0.90, 1.08, 0.86, 18, 28);
        let mut p = GroomParams::default();
        p.strands = strands;
        p.guides = 48;
        p.clumps = 8;
        generate(scalp, p)
    }

    #[test]
    fn instance_is_32_bytes() {
        assert_eq!(std::mem::size_of::<Instance>(), 32);
    }

    #[test]
    fn json_roundtrip() {
        let v = json::parse(r#"{"a":1,"b":[true,false,null,"hi\n"],"c":-2.5}"#).unwrap();
        let again = json::parse(&json::to_string(&v)).unwrap();
        assert_eq!(v, again);
    }

    #[test]
    fn roots_stay_planted_and_file_roundtrips() {
        let groom = head(1500);
        assert!(groom.scalp.tris.len() > 20);
        let mut pts = [Vec3::ZERO; MAX_SEGMENTS];
        for i in (0..groom.instances.len()).step_by(50) {
            eval_strand(&groom, i, 6, &mut pts);
            let inst = groom.instances[i];
            let (root, _) = groom.scalp.tris[inst.face as usize].sample(inst.bary_u, inst.bary_v);
            let err = (pts[0] - root).length();
            assert!(err < 1e-3, "raíz despegada {err}");
        }
        let bytes = format::write_groom(&groom);
        let view = format::instances_view(&bytes).unwrap();
        assert_eq!(view.len(), groom.instances.len());
        assert_eq!(view[10].face, groom.instances[10].face);
        let back = format::read_groom(&bytes).unwrap();
        assert_eq!(back.guides.len(), groom.guides.len());
        assert!((back.guides[3].rest[2].y - groom.guides[3].rest[2].y).abs() < 1e-5);
        let fp = footprint(
            groom.guides.len() as u32,
            groom.clumps.len() as u32,
            groom.instances.len() as u32,
        );
        assert_eq!(fp.bytes_per_strand, 32);
        assert!(fp.naive_mesh_bytes > fp.instance_bytes * 8);
    }

    #[test]
    fn stiffness_freezes_and_group_moves_together() {
        let scalp = plane_scalp(1.2, 1.2, 3);
        let mut p = GroomParams::default();
        p.strands = 800;
        p.guides = 16;
        p.clumps = 2;
        p.gravity = 0.0;
        p.fluff = 0.0;
        p.curl = 0.0;
        p.spread = 0.05;
        p.length = 0.8;
        let mut groom = generate(scalp, p);
        let rest_tip = groom.guides[0].rest[5];
        let mut frozen = Deform::default();
        frozen.bend = 0.8;
        frozen.wind = 0.0;
        frozen.stiffness = 1.0;
        deform_guides(&mut groom, &frozen);
        assert!((groom.guides[0].anim[5] - rest_tip).length() < 1e-4);
        let before0 = clump_tip_delta(&groom, 0, 40);
        let before1 = clump_tip_delta(&groom, 1, 40);

        let mut live = Deform::default();
        live.bend = 1.1;
        live.wind = 0.0;
        live.stiffness = 0.0;
        live.group_lock = 1.0;
        live.wind_dir = Vec3::X;
        deform_guides(&mut groom, &live);
        assert!(groom.guides[0].anim[5].x > rest_tip.x + 0.02);
        let d0 = clump_tip_delta(&groom, 0, 40);
        let d1 = clump_tip_delta(&groom, 1, 40);
        assert!(d0.x > before0.x + 0.02, "grupo 0 no acompañó: {before0:?} -> {d0:?}");
        assert!(d1.x > before1.x + 0.02, "grupo 1 no acompañó: {before1:?} -> {d1:?}");
    }

    #[test]
    fn glb_carries_pbr_groom_and_vrm() {
        let groom = head(400);
        let mut live = Deform::default();
        live.time = 0.4;
        let mut g2 = groom;
        deform_guides(&mut g2, &live);
        let opts = gltf::ExportOpts {
            ribbons: 300,
            segments: 5,
            springs: true,
            include_scalp: true,
        };
        let glb = gltf::export_glb(&g2, None, &opts).unwrap();
        let src = gltf::load_source_from_bytes(&glb).unwrap();
        assert!(src.doc.pointer(&["extensions", "SF_hair_groom"]).is_some());
        assert!(src
            .doc
            .pointer(&["extensionsUsed"])
            .and_then(|u| u.as_array())
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some("KHR_materials_anisotropy")));
        let mat = src.doc.pointer(&["materials", "0"]).unwrap();
        assert!(mat.get("pbrMetallicRoughness").is_some());
        assert!(mat.pointer(&["pbrMetallicRoughness", "baseColorTexture"]).is_none());
        assert!(src.doc.pointer(&["extensions", "VRMC_springBone", "springs"]).is_some());
        let scalp = gltf::scalp_from(&src.doc, &src.bin, Some("Cuero")).unwrap();
        assert!(!scalp.tris.is_empty());

        // Un VRM mínimo sobrevive al añadir pelo.
        let mut vrm = gltf::fresh_for_test();
        let mut human = json::Json::object();
        human.insert("specVersion", json::str_j("1.0"));
        let mut ext = json::Json::object();
        ext.insert("VRMC_vrm", human);
        vrm.insert("extensions", ext);
        let mut used = json::Json::array();
        used.push(json::str_j("VRMC_vrm"));
        vrm.insert("extensionsUsed", used);
        // triángulo
        inject_triangle(&mut vrm);
        let bin = triangle_bin();
        let source = gltf::Source { doc: vrm, bin };
        let scalp = gltf::scalp_from(&source.doc, &source.bin, None).unwrap();
        let mut params = GroomParams::default();
        params.strands = 200;
        params.guides = 8;
        params.clumps = 2;
        let groom = generate(scalp, params);
        let opts = gltf::ExportOpts {
            ribbons: 40,
            segments: 3,
            springs: true,
            include_scalp: false,
        };
        let out = gltf::export_glb(&groom, Some(&source), &opts).unwrap();
        let back = gltf::load_source_from_bytes(&out).unwrap();
        assert!(back.doc.pointer(&["extensions", "VRMC_vrm", "specVersion"]).is_some());
        assert_eq!(
            back.doc
                .pointer(&["extensions", "VRMC_vrm", "specVersion"])
                .and_then(|v| v.as_str()),
            Some("1.0")
        );
        assert!(gltf::has_vrm(&back.doc));
        let _ = build_ribbons(&groom, 10, 3);
    }

    fn triangle_bin() -> Vec<u8> {
        let mut bin = Vec::new();
        for v in [[0.0f32, 0.0, 0.0], [1.0, 0.2, 0.0], [0.2, 0.0, 1.0]] {
            for c in v {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        for _ in 0..3 {
            bin.extend_from_slice(&0.0f32.to_le_bytes());
            bin.extend_from_slice(&1.0f32.to_le_bytes());
            bin.extend_from_slice(&0.0f32.to_le_bytes());
        }
        let indices = [0u16, 1, 2];
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        bin
    }

    fn inject_triangle(doc: &mut json::Json) {
        // positions 36 bytes, normals 36, indices 6
        let mut views = json::Json::array();
        let mut accs = json::Json::array();
        let specs = [(0i64, 36i64, 5126i64, 3i64, "VEC3"), (36, 36, 5126, 3, "VEC3"), (72, 6, 5123, 3, "SCALAR")];
        for (i, (off, len, ctype, count, ty)) in specs.iter().enumerate() {
            let mut view = json::Json::object();
            view.insert("buffer", json::num_i(0));
            view.insert("byteOffset", json::num_i(*off));
            view.insert("byteLength", json::num_i(*len));
            views.push(view);
            let mut acc = json::Json::object();
            acc.insert("bufferView", json::num_i(i as i64));
            acc.insert("componentType", json::num_i(*ctype));
            acc.insert("count", json::num_i(*count));
            acc.insert("type", json::str_j(ty));
            if *ty == "VEC3" && i == 0 {
                acc.insert(
                    "min",
                    json::Json::Arr(vec![json::num_f(0.0), json::num_f(0.0), json::num_f(0.0)]),
                );
                acc.insert(
                    "max",
                    json::Json::Arr(vec![json::num_f(1.0), json::num_f(0.2), json::num_f(1.0)]),
                );
            }
            accs.push(acc);
        }
        doc.insert("bufferViews", views);
        doc.insert("accessors", accs);
        let mut attrs = json::Json::object();
        attrs.insert("POSITION", json::num_i(0));
        attrs.insert("NORMAL", json::num_i(1));
        let mut prim = json::Json::object();
        prim.insert("attributes", attrs);
        prim.insert("indices", json::num_i(2));
        let mut prims = json::Json::array();
        prims.push(prim);
        let mut mesh = json::Json::object();
        mesh.insert("name", json::str_j("Head"));
        mesh.insert("primitives", prims);
        let mut meshes = json::Json::array();
        meshes.push(mesh);
        doc.insert("meshes", meshes);
        let mut node = json::Json::object();
        node.insert("name", json::str_j("Head"));
        node.insert("mesh", json::num_i(0));
        let mut nodes = json::Json::array();
        nodes.push(node);
        doc.insert("nodes", nodes);
        let mut scene_nodes = json::Json::array();
        scene_nodes.push(json::num_i(0));
        let mut scene = json::Json::object();
        scene.insert("nodes", scene_nodes);
        let mut scenes = json::Json::array();
        scenes.push(scene);
        doc.insert("scenes", scenes);
        doc.insert("scene", json::num_i(0));
        let mut buffers = json::Json::array();
        let mut buffer = json::Json::object();
        buffer.insert("byteLength", json::num_i(78));
        buffers.push(buffer);
        doc.insert("buffers", buffers);
    }

    /// El dorado esta versionado: si el motor cambia de comportamiento, el
    /// test falla y obliga a regenerarlo a proposito.
    #[test]
    fn golden_matches_the_engine() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let scalp_text = std::fs::read_to_string(root.join("assets/scalp.json")).unwrap();
        let scalp = crate::scalp::from_json(&crate::json::parse(&scalp_text).unwrap()).unwrap();
        let golden = std::fs::read_to_string(root.join("tests/golden/groom.json")).unwrap();
        let fresh = crate::json::to_string(&crate::parity::fingerprint(&scalp));
        assert_eq!(
            fresh,
            golden,
            "el motor cambio: regenera el dorado con \n             hebras sello --cuero assets/scalp.json --salida tests/golden/groom.json"
        );
    }

    /// El activo del visor tiene que ser el mismo cuero que genera el motor.
    #[test]
    fn scalp_asset_is_the_procedural_scalp() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let asset = std::fs::read_to_string(root.join("assets/scalp.json")).unwrap();
        let procedural = crate::scalp::ellipsoid_scalp(
            0.90,
            1.08,
            0.86,
            crate::parity::STACKS,
            crate::parity::SLICES,
        );
        assert_eq!(
            crate::json::to_string(&crate::scalp::to_json(&procedural)),
            asset,
            "el activo del visor no coincide con el cuero procedural: \n             regenera con hebras cuero --salida assets/scalp.json"
        );
    }

    #[cfg(unix)]
    #[test]
    fn mmap_roundtrip() {
        let groom = head(300);
        let bytes = format::write_groom(&groom);
        let path = std::env::temp_dir().join("hebras-test.hbg");
        std::fs::write(&path, &bytes).unwrap();
        let map = mmap::Mmap::open(&path).unwrap();
        let header = map.header().unwrap();
        assert_eq!(header.strands, 300);
        assert_eq!(map.instances().unwrap().len(), 300);
        let _ = Instant::now();
    }
}
