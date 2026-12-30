use hmf::{Chunk, import::from_glb, read, vertex::*, write};
use serde_json::json;

/// Triángulo con 2 huesos, generado en memoria.
fn glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for f in [0f32, 0., 0., 1., 0., 0., 0., 2., 0.] { bin.extend(f.to_le_bytes()); } // pos 36
    for _ in 0..3 { for f in [0f32, 0., 1.] { bin.extend(f.to_le_bytes()); } } // normal 36
    for _ in 0..3 { bin.extend([0u8, 1, 0, 0]); } // joints 12
    for _ in 0..3 { for f in [0.75f32, 0.25, 0., 0.] { bin.extend(f.to_le_bytes()); } } // weights 48
    let j = json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer":0,"byteOffset":0,"byteLength":36},
            {"buffer":0,"byteOffset":36,"byteLength":36},
            {"buffer":0,"byteOffset":72,"byteLength":12},
            {"buffer":0,"byteOffset":84,"byteLength":48}],
        "accessors": [
            {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,2,0]},
            {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},
            {"bufferView":2,"componentType":5121,"count":3,"type":"VEC4"},
            {"bufferView":3,"componentType":5126,"count":3,"type":"VEC4"}],
        "meshes": [{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"JOINTS_0":2,"WEIGHTS_0":3}}]}],
        "skins": [{"joints":[1,2]}],
        "nodes": [{"mesh":0,"skin":0},{"name":"hips","children":[2]},{"name":"spine","translation":[0,1,0]}]
    });
    let mut js = serde_json::to_vec(&j).unwrap();
    js.resize(js.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let mut out = b"glTF".to_vec();
    for v in [2u32, (28 + js.len() + bin.len()) as u32, js.len() as u32] { out.extend(v.to_le_bytes()); }
    out.extend(b"JSON");
    out.extend(&js);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(&bin);
    out
}

#[test]
fn glb_to_hmf_roundtrip() {
    let imp = from_glb(&glb()).unwrap();
    let file = write(&imp.chunks).unwrap();
    assert_eq!(read(&file).unwrap(), imp.chunks);
    let mesh = &imp.chunks[1].data;
    assert_eq!(mesh.len(), 64 + 3 * 24 + 3 * 2);
    assert_eq!(&mesh[64 + 16..64 + 24], &[0, 1, 0, 0, 191, 64, 0, 0]);
    assert!(imp.warnings.is_empty());
}

#[test]
fn rejects_corruption() {
    let file = write(&from_glb(&glb()).unwrap().chunks).unwrap();
    assert!(read(&file[..file.len() - 1]).is_err());
    let mut bad = file.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(read(&bad).is_err());
    // Offset malicioso con hash recalculado.
    let mut evil = file;
    evil[72..80].copy_from_slice(&u64::MAX.to_le_bytes());
    let h = blake3::hash(&evil[64..]);
    evil[32..64].copy_from_slice(h.as_bytes());
    assert!(read(&evil).is_err());
}

#[test]
fn dedupes_identical_chunks() {
    let c = Chunk { id: *b"TEX ", flags: 1, data: (0..4096u32).flat_map(|i| *blake3::hash(&i.to_le_bytes()).as_bytes()).collect() };
    let one = write(std::slice::from_ref(&c)).unwrap().len();
    assert!(write(&[c.clone(), c]).unwrap().len() <= one + 64);
}

#[test]
fn quantization_error_is_bounded() {
    for i in 0..2000 {
        let t = i as f32 * 0.37;
        let n = [t.sin() * (t * 0.7).cos(), t.sin() * (t * 0.7).sin(), t.cos()];
        let d = oct_decode(oct_encode(n));
        let dot: f32 = (0..3).map(|k| n[k] * d[k]).sum();
        assert!(dot > 0.9998, "{n:?} {d:?}");
        let w = weights8([t.sin().abs(), t.cos().abs(), 0.1, 0.0]);
        assert_eq!(w.iter().map(|&v| v as u32).sum::<u32>(), 255);
    }
}

#[test]
fn export_and_reimport() {
    let a = from_glb(&glb()).unwrap().chunks;
    let b = from_glb(&hmf::export::to_glb(&a).unwrap()).unwrap().chunks;
    let mesh = |c: &[Chunk]| c.iter().find(|c| c.id == *b"MESH").unwrap().data.clone();
    assert_eq!(mesh(&a), mesh(&b));
}

#[test]
fn rejects_external_path_escape() {
    let gltf = br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"../x.bin","byteLength":1}]}"#;
    assert!(hmf::import::from_gltf(gltf, Some(std::path::Path::new("."))).is_err());
}
