//! Evaluación perezosa. Una hebra, S segmentos: O(S) con S ≤ 16.
//! No reserva por hebra: el llamador presta el buffer.

use crate::groom::{unpack_freq, unpack_len, Groom, Guide, CPS};
use crate::math::{basis, lerp, sample_catmull, splitmix, u01, uq8, signed, Vec3};
use crate::scalp::push_ellipsoid;

pub const MAX_SEGMENTS: usize = 16;

#[derive(Clone, Debug)]
pub struct RibbonMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub tangents: Vec<[f32; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// Cadenas de huesos, una por grupo: 4 posiciones de reposo.
    pub clump_chains: Vec<[Vec3; 4]>,
}

pub fn eval_strand(groom: &Groom, index: usize, segments: usize, out: &mut [Vec3]) {
    let segments = segments.clamp(2, MAX_SEGMENTS).min(out.len());
    let inst = groom.instances[index];
    let tri = &groom.scalp.tris[inst.face as usize];
    let (root, normal) = tri.sample(inst.bary_u, inst.bary_v);
    let (tng, bit) = basis(normal);
    let g0 = &groom.guides[inst.guide0 as usize];
    let g1 = &groom.guides[inst.guide1 as usize];
    let w = uq8(inst.weight0);
    let clump = groom.clumps[inst.clump as usize];
    let driver = &groom.guides[clump.driver as usize];
    let length_scale = unpack_len(inst.length_q);
    let mean_len = (groom.params.length * groom.radius).max(1e-4);
    let fluff = groom.params.fluff.clamp(0.0, 1.5);
    let layer_tight = match inst.layer {
        2 => 0.12,
        1 => 0.62,
        _ => 1.0,
    };
    let az = uq8(inst.azimuth_q) * std::f32::consts::TAU;
    let frizz = uq8(inst.frizz_q);
    let curl = uq8(inst.curl_q);
    let freq = unpack_freq(inst.freq_q);
    let spread = groom.params.spread.max(0.0) * uq8(inst.spread_q);

    for s in 0..segments {
        let u = s as f32 / (segments as f32 - 1.0);
        let l0 = guide_local(g0, u);
        let l1 = guide_local(g1, u);
        let mut local = (l0 * w) + (l1 * (1.0 - w));
        local = local * length_scale;
        let ld = guide_local(driver, u) * length_scale;
        let loosen = 1.0 - fluff * u * u;
        let tight = (clump.tightness * layer_tight * loosen).clamp(0.0, 0.94);
        local = local.lerp(ld, tight);
        let splay = spread * mean_len * 0.22 * u;
        local.x += az.cos() * splay;
        local.z += az.sin() * splay;
        let h1 = splitmix((inst.seed as u64) ^ ((s as u64) << 17) ^ 0x51);
        let h2 = splitmix(h1 ^ 0x9E37);
        let amp = frizz * mean_len * u * u * 0.28;
        local.x += signed(h1) * amp;
        local.z += signed(h2) * amp;
        let mut p = root + tng * local.x + normal * local.y + bit * local.z;
        if u > 0.02 && u < 0.42 {
            let rise = (p - root).dot(normal);
            let min_r = mean_len * 0.02 * u;
            if rise < min_r {
                p = p + normal * (min_r - rise);
            }
        }
        if u > 0.03 {
            if let Some((c, r)) = groom.scalp.ellipsoid {
                p = push_ellipsoid(p, c, r, 0.015);
            }
        }
        out[s] = p;
    }
    apply_curl(out, segments, az, freq, curl, mean_len, normal);
}

#[inline]
fn guide_local(g: &Guide, u: f32) -> Vec3 {
    let pts = &g.anim[..CPS];
    let d = sample_catmull(pts, u) - g.anim[0];
    Vec3::new(
        d.dot(g.root_tangent),
        d.dot(g.root_normal),
        d.dot(g.root_bitangent),
    )
}

fn apply_curl(pts: &mut [Vec3], n: usize, az: f32, freq: f32, curl: f32, mean_len: f32, normal: Vec3) {
    if curl < 0.02 || n < 3 {
        return;
    }
    let mut side = basis(normal).0;
    let mut shifted = [Vec3::ZERO; MAX_SEGMENTS];
    for i in 0..n {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(n - 1)];
        let tang = (next - prev).normalized_or(normal);
        side = (side - tang * side.dot(tang)).normalized_or(basis(tang).0);
        let binorm = tang.cross(side).normalized_or(basis(tang).1);
        let u = i as f32 / (n as f32 - 1.0);
        let ang = az + u * freq * std::f32::consts::TAU;
        let rad = curl * mean_len * 0.06 * (u * std::f32::consts::PI).sin();
        shifted[i] = pts[i] + side * ang.cos() * rad + binorm * ang.sin() * rad;
    }
    pts[..n].copy_from_slice(&shifted[..n]);
}

pub fn strand_rgba(seed: u32, u: f32) -> [u8; 4] {
    let m = u01(splitmix(seed as u64));
    let root = Vec3::new(0.52, 0.31, 0.16).lerp(Vec3::new(0.06, 0.035, 0.022), m);
    let tip = root.lerp(Vec3::new(0.78, 0.56, 0.32), 0.26 + 0.28 * (1.0 - m));
    let ao = lerp(0.58, 1.0, u.clamp(0.0, 1.0).powf(0.48));
    let mut c = root.lerp(tip, u.powf(0.8)) * ao;
    let jit = signed(splitmix(seed as u64 ^ 0xA5A5)) * 0.035;
    c.x = (c.x + jit).clamp(0.0, 1.0);
    c.y = (c.y + jit * 0.45).clamp(0.0, 1.0);
    c.z = (c.z - jit * 0.2).clamp(0.0, 1.0);
    [
        (c.x * 255.0 + 0.5) as u8,
        (c.y * 255.0 + 0.5) as u8,
        (c.z * 255.0 + 0.5) as u8,
        255,
    ]
}

pub fn build_ribbons(groom: &Groom, count: usize, segments: usize) -> RibbonMesh {
    let segments = segments.clamp(2, MAX_SEGMENTS);
    let total = groom.instances.len().max(1);
    let count = count.min(total).max(1);
    let step = (total / count).max(1);
    let mut mesh = RibbonMesh {
        positions: Vec::with_capacity(count * segments * 2),
        normals: Vec::with_capacity(count * segments * 2),
        uvs: Vec::with_capacity(count * segments * 2),
        colors: Vec::with_capacity(count * segments * 2),
        tangents: Vec::with_capacity(count * segments * 2),
        joints: Vec::with_capacity(count * segments * 2),
        weights: Vec::with_capacity(count * segments * 2),
        indices: Vec::with_capacity(count * (segments - 1) * 6),
        clump_chains: Vec::new(),
    };
    let mut pts = [Vec3::ZERO; MAX_SEGMENTS];
    let mut emitted = 0usize;
    let mut i = 0usize;
    while emitted < count && i < total {
        eval_strand(groom, i, segments, &mut pts);
        let inst = groom.instances[i];
        let (_, normal) = groom.scalp.tris[inst.face as usize].sample(inst.bary_u, inst.bary_v);
        let (_, bit) = basis(normal);
        let base = mesh.positions.len() as u32;
        let width_mul = 0.45 + uq8(inst.width_q);
        for s in 0..segments {
            let u = s as f32 / (segments as f32 - 1.0);
            let prev = pts[s.saturating_sub(1)];
            let next = pts[(s + 1).min(segments - 1)];
            let tang = (next - prev).normalized_or(normal);
            let side = (bit - tang * bit.dot(tang)).normalized_or(basis(tang).0);
            let half = groom.radius * 0.00145 * width_mul * lerp(1.0, 0.2, u);
            let nrm = tang.cross(side).normalized_or(normal);
            let col = strand_rgba(inst.seed, u);
            let (j0, j1, w0, w1) = bone_weights(inst.clump, u);
            for (sign, v) in [(-1.0_f32, 0.0_f32), (1.0, 1.0)] {
                let p = pts[s] + side * (half * sign);
                mesh.positions.push([p.x, p.y, p.z]);
                mesh.normals.push([nrm.x, nrm.y, nrm.z]);
                mesh.uvs.push([u, v]);
                mesh.colors.push(col);
                mesh.tangents.push([tang.x, tang.y, tang.z, 1.0]);
                mesh.joints.push([j0, j1, 0, 0]);
                mesh.weights.push([w0, w1, 0.0, 0.0]);
            }
            if s + 1 < segments {
                let a = base + (s as u32) * 2;
                mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
            }
        }
        emitted += 1;
        i += step;
    }
    mesh.clump_chains = clump_chains(groom);
    mesh
}

fn bone_weights(clump: u16, u: f32) -> (u16, u16, f32, f32) {
    let f = (u.clamp(0.0, 1.0) * 3.0).min(2.999);
    let i0 = f.floor() as u16;
    let i1 = i0 + 1;
    let fr = f - i0 as f32;
    let base = clump.saturating_mul(4);
    (base + i0, base + i1, 1.0 - fr, fr)
}

pub fn clump_chains(groom: &Groom) -> Vec<[Vec3; 4]> {
    groom
        .clumps
        .iter()
        .map(|c| {
            let g = &groom.guides[c.driver as usize];
            let mut chain = [Vec3::ZERO; 4];
            for k in 0..4 {
                let u = k as f32 / 3.0;
                chain[k] = sample_catmull(&g.anim[..CPS], u);
            }
            chain
        })
        .collect()
}

/// Dirección media del desplazamiento de las puntas de un grupo. Para pruebas.
pub fn clump_tip_delta(groom: &Groom, clump: u16, samples: usize) -> Vec3 {
    let mut acc = Vec3::ZERO;
    let mut n = 0.0;
    let mut pts = [Vec3::ZERO; MAX_SEGMENTS];
    for (i, inst) in groom.instances.iter().enumerate() {
        if inst.clump != clump {
            continue;
        }
        eval_strand(groom, i, 6, &mut pts);
        let (root, _) = groom.scalp.tris[inst.face as usize].sample(inst.bary_u, inst.bary_v);
        acc = acc + (pts[5] - root);
        n += 1.0;
        if n as usize >= samples {
            break;
        }
    }
    if n == 0.0 {
        Vec3::ZERO
    } else {
        acc * (1.0 / n)
    }
}
