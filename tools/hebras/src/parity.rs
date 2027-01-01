//! Huella del groom: el contrato que comparan el motor nativo y su espejo TS.
//!
//! El dorado se genera aqui y se versiona en tests/golden/. El espejo TS
//! produce la misma estructura (artifacts/viewers/hebras/src/lib/hebras/parity.ts) y
//! artifacts/viewers/hebras/scripts/parity.mjs mide la desviacion entre las dos.

use crate::eval::{eval_strand, MAX_SEGMENTS};
use crate::groom::{generate, unpack_freq, unpack_len, GroomParams};
use crate::json::{self, Json};
use crate::math::{uq8, Vec3};
use crate::scalp::Scalp;

pub const FINGERPRINT_VERSION: i64 = 1;
pub const GUIDES: u32 = 48;
pub const CLUMPS: u32 = 8;
pub const STRANDS: u32 = 512;
pub const SAMPLE: usize = 64;
pub const SEED: u32 = 7;
pub const STACKS: usize = 22;
pub const SLICES: usize = 32;

/// Forma de referencia. Los dos lados deben usar exactamente estos valores.
pub fn reference_params() -> GroomParams {
    GroomParams {
        seed: SEED,
        guides: GUIDES,
        clumps: CLUMPS,
        strands: STRANDS,
        ..GroomParams::default()
    }
}

/// Huella completa: guias, grupos, hebras muestreadas y sus puntas.
/// El cuero entra como dato: el motor y el espejo usan la misma malla.
pub fn fingerprint(scalp: &Scalp) -> Json {
    let params = reference_params();
    let groom = generate(scalp.clone(), params.clone());

    let mut root = Json::object();
    root.insert("version", json::num_i(FINGERPRINT_VERSION));
    root.insert("seed", json::num_i(params.seed as i64));

    let mut shape = Json::object();
    shape.insert("guides", json::num_i(params.guides as i64));
    shape.insert("clumps", json::num_i(params.clumps as i64));
    shape.insert("strands", json::num_i(params.strands as i64));
    shape.insert("length", json::num_f(params.length as f64));
    shape.insert("gravity", json::num_f(params.gravity as f64));
    shape.insert("fluff", json::num_f(params.fluff as f64));
    shape.insert("clump_tight", json::num_f(params.clump_tight as f64));
    shape.insert("spread", json::num_f(params.spread as f64));
    shape.insert("curl", json::num_f(params.curl as f64));
    root.insert("params", shape);

    let mut scalp_json = Json::object();
    scalp_json.insert("tris", json::num_i(groom.scalp.tris.len() as i64));
    scalp_json.insert("total_area", json::num_f(groom.scalp.total_area as f64));
    scalp_json.insert("radius", json::num_f(groom.radius as f64));
    // Huella de la tabla de alias: si difiere, los dos lados muestrean
    // caras distintas aunque el cuero sea el mismo.
    let mut ah: u64 = 0xcbf29ce484222325;
    for (i, p) in groom.scalp.prob.iter().enumerate() {
        ah ^= (p.to_bits() as u64) ^ ((i as u64) << 32);
        ah = ah.wrapping_mul(0x100000001b3);
        ah ^= (groom.scalp.alias[i] as u64) << 8;
        ah = ah.wrapping_mul(0x100000001b3);
    }
    scalp_json.insert("alias_hash", json::str_j(&format!("{ah:016x}")));
    root.insert("scalp", scalp_json);

    let mut guides = Json::array();
    for g in &groom.guides {
        let mut gj = Json::object();
        let mut rest = Json::array();
        for p in &g.rest {
            rest.push(json::num_f(p.x as f64));
            rest.push(json::num_f(p.y as f64));
            rest.push(json::num_f(p.z as f64));
        }
        gj.insert("rest", rest);
        gj.insert("clump", json::num_i(g.clump as i64));
        gj.insert("phase", json::num_f(g.phase as f64));
        gj.insert("length", json::num_f(g.length as f64));
        guides.push(gj);
    }
    root.insert("guides", guides);

    let mut clumps = Json::array();
    for c in &groom.clumps {
        let mut cj = Json::object();
        cj.insert("driver", json::num_i(c.driver as i64));
        cj.insert("phase", json::num_f(c.phase as f64));
        cj.insert("tightness", json::num_f(c.tightness as f64));
        cj.insert("response", json::num_f(c.response as f64));
        clumps.push(cj);
    }
    root.insert("clumps", clumps);

    let mut instances = Json::array();
    let mut tips = Json::array();
    let mut pts = [Vec3::ZERO; MAX_SEGMENTS];
    for i in 0..groom.instances.len().min(SAMPLE) {
        let inst = groom.instances[i];
        let mut ij = Json::object();
        ij.insert("face", json::num_i(inst.face as i64));
        ij.insert("bary_u", json::num_i(inst.bary_u as i64));
        ij.insert("bary_v", json::num_i(inst.bary_v as i64));
        ij.insert("guide0", json::num_i(inst.guide0 as i64));
        ij.insert("guide1", json::num_i(inst.guide1 as i64));
        ij.insert("weight0", json::num_i(inst.weight0 as i64));
        ij.insert("clump", json::num_i(inst.clump as i64));
        ij.insert("layer", json::num_i(inst.layer as i64));
        ij.insert("length", json::num_f(unpack_len(inst.length_q) as f64));
        ij.insert("frizz", json::num_f(uq8(inst.frizz_q) as f64));
        ij.insert("curl", json::num_f(uq8(inst.curl_q) as f64));
        ij.insert("freq", json::num_f(unpack_freq(inst.freq_q) as f64));
        ij.insert(
            "azimuth",
            json::num_f((uq8(inst.azimuth_q) * std::f32::consts::TAU) as f64),
        );
        ij.insert("spread", json::num_f(uq8(inst.spread_q) as f64));
        ij.insert("width", json::num_f(uq8(inst.width_q) as f64));
        ij.insert("seed", json::num_i(inst.seed as i64));
        // Los dos valores con los que se elige la cara: si difieren, el
        // divergimiento viene del muestreo, no de la tabla.
        ij.insert("u", json::num_f(crate::math::u01(crate::math::hash_u(params.seed, i as u32, 1)) as f64));
        ij.insert("v", json::num_f(crate::math::u01(crate::math::hash_u(params.seed, i as u32, 2)) as f64));
        instances.push(ij);

        eval_strand(&groom, i, 6, &mut pts);
        tips.push(json::num_f(pts[5].x as f64));
        tips.push(json::num_f(pts[5].y as f64));
        tips.push(json::num_f(pts[5].z as f64));
    }
    root.insert("instances", instances);
    root.insert("tips", tips);
    root
}
