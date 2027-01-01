//! Ida y vuelta hebras -> GLB -> HMF -> GLB: hueso de cabeza, color y posiciones.
use hebras::gltf::{ExportOpts, export_glb, load_source_from_bytes};
use hebras::{groom, scalp::ellipsoid_scalp};

fn groom() -> groom::Groom {
    let mut p = groom::GroomParams::default();
    p.strands = 400;
    groom::generate(ellipsoid_scalp(0.9, 1.08, 0.86, 10, 12), p)
}

fn opts(springs: bool) -> ExportOpts {
    ExportOpts { ribbons: 60, segments: 4, springs, include_scalp: false }
}

/// Caja y colores de la malla de cintas de un GLB.
fn ribbons(glb: &[u8]) -> ([f32; 3], [f32; 3], Vec<[u8; 4]>) {
    let g = gltf::Gltf::from_slice(glb).unwrap();
    let blob = g.blob.clone().unwrap();
    let mesh = g.meshes().find(|m| m.name() == Some("HebrasCintas")).unwrap();
    let prim = mesh.primitives().next().unwrap();
    let r = prim.reader(|_| Some(&blob));
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in r.read_positions().unwrap() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi, r.read_colors(0).unwrap().into_rgba_u8().collect())
}

fn check(glb: &[u8]) -> Vec<u8> {
    let packed = hmf::write(&hmf::import::from_glb(glb).expect("HMF acepta el pelo").chunks).unwrap();
    let chunks = hmf::read(&packed).unwrap();
    assert!(chunks.iter().any(|c| c.id == *b"COLR" && c.flags == hmf::COLR_RGBA8));
    let back = hmf::export::to_glb(&chunks).unwrap();
    let (a, b) = (ribbons(glb), ribbons(&back));
    for k in 0..3 {
        assert!((a.0[k] - b.0[k]).abs() < 1e-3 && (a.1[k] - b.1[k]).abs() < 1e-3, "{a:?} {b:?}", a = (a.0, a.1), b = (b.0, b.1));
    }
    let (mut x, mut y) = (a.2, b.2);
    x.sort();
    y.sort();
    assert_eq!(x, y, "el color por vértice se conserva");
    packed
}

#[test]
fn standalone_hair_packs_with_and_without_springs() {
    for springs in [true, false] {
        check(&export_glb(&groom(), None, &opts(springs)).unwrap());
    }
}

/// Personaje mínimo con la cabeza desplazada y girada respecto al origen.
fn humanoid() -> Vec<u8> {
    let (s, c) = (0.3f32.sin(), 0.3f32.cos());
    // Inversa de T(0,1.5,0)·Ry(0.6), en columna mayor.
    let (co, si) = (0.6f32.cos(), 0.6f32.sin());
    let ibm: [f32; 16] = [co, 0., si, 0., 0., 1., 0., 0., -si, 0., co, 0., 0., -1.5, 0., 1.];
    let bin: Vec<u8> = ibm.iter().flat_map(|f| f.to_le_bytes()).collect();
    let mut js = serde_json::to_vec(&serde_json::json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Head", "translation": [0, 1.5, 0], "rotation": [0, s, 0, c]}],
        "skins": [{"joints": [0], "inverseBindMatrices": 0}],
        "buffers": [{"byteLength": 64}], "bufferViews": [{"buffer": 0, "byteLength": 64}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 1, "type": "MAT4"}]
    }))
    .unwrap();
    js.resize(js.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    for v in [2, (28 + js.len() + bin.len()) as u32, js.len() as u32] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"JSON");
    out.extend(&js);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    out
}

#[test]
fn hair_on_existing_head_keeps_bind_pose() {
    let src = load_source_from_bytes(&humanoid()).unwrap();
    for springs in [true, false] {
        check(&export_glb(&groom(), Some(&src), &opts(springs)).unwrap());
    }
}

#[test]
fn colr_with_wrong_length_is_rejected() {
    let glb = export_glb(&groom(), None, &opts(false)).unwrap();
    let mut chunks = hmf::import::from_glb(&glb).unwrap().chunks;
    chunks.iter_mut().find(|c| c.id == *b"COLR").unwrap().data.pop();
    assert!(hmf::export::to_glb(&chunks).is_err());
}
