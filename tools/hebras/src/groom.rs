//! Generación procedural. Θ(H) escrituras secuenciales de 32 bytes.
//! La búsqueda de guías es O(1) esperada: rejilla espacial, no O(H·G).

use crate::math::{basis, hash_u, lerp, q8, q16, u01, uq8, uq16, Vec3};
use crate::scalp::Scalp;

pub const CPS: usize = 6;
pub const INSTANCE_BYTES: usize = 32;

pub const LAYER_UNDER: u8 = 0;
pub const LAYER_AWN: u8 = 1;
pub const LAYER_FLY: u8 = 2;

/// Registro de hebra. 32 bytes, alineado a 4. Un millón cabe en 32 MiB.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub face: u32,
    pub bary_u: u16,
    pub bary_v: u16,
    pub guide0: u16,
    pub guide1: u16,
    pub clump: u16,
    pub length_q: u16,
    pub seed: u32,
    pub weight0: u8,
    pub layer: u8,
    pub width_q: u8,
    pub frizz_q: u8,
    pub curl_q: u8,
    pub azimuth_q: u8,
    pub spread_q: u8,
    pub freq_q: u8,
    pub pad: u32,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            face: 0,
            bary_u: 0,
            bary_v: 0,
            guide0: 0,
            guide1: 0,
            clump: 0,
            length_q: 0,
            seed: 0,
            weight0: 255,
            layer: 0,
            width_q: 128,
            frizz_q: 0,
            curl_q: 0,
            azimuth_q: 0,
            spread_q: 128,
            freq_q: 128,
            pad: 0,
        }
    }
}

const _: () = assert!(std::mem::size_of::<Instance>() == INSTANCE_BYTES);
const _: () = assert!(std::mem::align_of::<Instance>() == 4);

#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub rest: [Vec3; CPS],
    pub anim: [Vec3; CPS],
    pub root_normal: Vec3,
    pub root_tangent: Vec3,
    pub root_bitangent: Vec3,
    pub length: f32,
    pub clump: u16,
    pub phase: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Clump {
    pub driver: u16,
    pub phase: f32,
    pub tightness: f32,
    /// Respuesta al viento respecto al resto del grupo. 1 = sigue al grupo.
    pub response: f32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct GroomParams {
    pub seed: u32,
    pub guides: u32,
    pub clumps: u32,
    pub strands: u32,
    /// Longitud media como fracción del radio del cuero.
    pub length: f32,
    pub gravity: f32,
    pub fluff: f32,
    pub clump_tight: f32,
    pub spread: f32,
    pub curl: f32,
}

impl Default for GroomParams {
    fn default() -> Self {
        Self {
            seed: 7,
            guides: 140,
            clumps: 18,
            strands: 16_000,
            length: 0.62,
            gravity: 0.46,
            fluff: 0.74,
            clump_tight: 0.58,
            spread: 0.7,
            curl: 0.38,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Groom {
    pub scalp: Scalp,
    pub guides: Vec<Guide>,
    pub clumps: Vec<Clump>,
    pub instances: Vec<Instance>,
    pub params: GroomParams,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug)]
struct GridRef {
    origin: Vec3,
    cell: f32,
    dim: [i32; 3],
}

/// Coste de almacenamiento. No incluye la malla de cinta (eso es un LOD).
#[derive(Clone, Copy, Debug)]
pub struct Footprint {
    pub header_bytes: u64,
    pub guide_bytes: u64,
    pub clump_bytes: u64,
    pub instance_bytes: u64,
    pub total_bytes: u64,
    pub bytes_per_strand: u64,
    /// Malla ingenua: 8 segmentos, 2 vértices, pos+normal+uv+color.
    pub naive_mesh_bytes: u64,
}

impl Groom {
    pub fn footprint(&self) -> Footprint {
        footprint(self.guides.len() as u32, self.clumps.len() as u32, self.instances.len() as u32)
    }
}

pub fn footprint(guides: u32, clumps: u32, strands: u32) -> Footprint {
    let header_bytes = 128u64;
    let guide_bytes = guides as u64 * (8 + 12 + 12 + 12 + 4 + CPS as u64 * 12);
    let clump_bytes = clumps as u64 * 16;
    let instance_bytes = strands as u64 * INSTANCE_BYTES as u64;
    let total_bytes = header_bytes + guide_bytes + clump_bytes + instance_bytes;
    // 9 vértices de cinta * (12+12+8+4) + índices
    let naive_mesh_bytes = strands as u64 * (9 * 36 + 8 * 6 * 4);
    Footprint {
        header_bytes,
        guide_bytes,
        clump_bytes,
        instance_bytes,
        total_bytes,
        bytes_per_strand: INSTANCE_BYTES as u64,
        naive_mesh_bytes,
    }
}

pub fn generate(scalp: Scalp, params: GroomParams) -> Groom {
    assert!(!scalp.tris.is_empty(), "el cuero cabelludo no tiene caras");
    let guides_n = (params.guides as usize).clamp(4, 4096);
    let clumps_n = (params.clumps as usize).clamp(1, guides_n);
    let strands = params.strands.max(1);
    let radius = estimate_radius(&scalp);

    let mut guides = place_guides(&scalp, &params, guides_n, radius);
    let clumps = cluster_clumps(&mut guides, clumps_n, params.clump_tight, params.seed);
    let (gref, head, next, items) = build_grid(&guides);

    let mut instances = vec![Instance::default(); strands as usize];
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    let chunk = (strands as usize).div_ceil(threads);

    let scalp_ref = &scalp;
    let guides_ref = &guides;
    let head_ref = &head;
    let next_ref = &next;
    let items_ref = &items;
    let params_ref = &params;
    std::thread::scope(|scope| {
        let mut rest = instances.as_mut_slice();
        let mut offset = 0u32;
        while !rest.is_empty() {
            let take = chunk.min(rest.len());
            let (part, tail) = rest.split_at_mut(take);
            rest = tail;
            let start = offset;
            offset += take as u32;
            scope.spawn(move || {
                fill_instances(
                    part,
                    start,
                    scalp_ref,
                    guides_ref,
                    gref,
                    head_ref,
                    next_ref,
                    items_ref,
                    params_ref,
                );
            });
        }
    });

    // Conteos por grupo, O(H) lineal adicional, una pasada.
    let mut clumps = clumps;
    for inst in &instances {
        let c = inst.clump as usize;
        if c < clumps.len() {
            clumps[c].count += 1;
        }
    }

    Groom {
        scalp,
        guides,
        clumps,
        instances,
        params,
        radius,
    }
}

fn estimate_radius(scalp: &Scalp) -> f32 {
    if let Some((_, r)) = scalp.ellipsoid {
        return (r.x + r.y + r.z) / 3.0;
    }
    let mut acc = 0.0;
    let mut n = 0.0_f32;
    for t in &scalp.tris {
        let c = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
        acc += (c - scalp.center).length();
        n += 1.0;
    }
    (acc / n.max(1.0)).max(0.05)
}

fn place_guides(scalp: &Scalp, params: &GroomParams, n: usize, radius: f32) -> Vec<Guide> {
    let mean = (scalp.total_area / n as f32).sqrt();
    let min_dist = mean * 0.62;
    let min_d2 = min_dist * min_dist;
    let mut roots: Vec<(Vec3, Vec3, u32, u16, u16)> = Vec::with_capacity(n);
    let mut attempts = 0;
    let max_attempts = n * 48;
    while roots.len() < n && attempts < max_attempts {
        attempts += 1;
        let h = hash_u(params.seed, attempts as u32, 11);
        let face = scalp.sample_face(u01(h), u01(hash_u(params.seed, attempts as u32, 12)));
        let (bu, bv) = bary_from_hash(hash_u(params.seed, attempts as u32, 13));
        let (p, normal) = scalp.tris[face].sample(bu, bv);
        let ok = roots.iter().all(|(q, _, _, _, _)| (*q - p).length_sq() >= min_d2);
        if ok || attempts > n * 24 {
            roots.push((p, normal, attempts as u32, bu, bv));
        }
    }
    while roots.len() < n {
        let i = roots.len() as u32;
        let h = hash_u(params.seed, i, 14);
        let face = scalp.sample_face(u01(h), u01(hash_u(params.seed, i, 15)));
        let (bu, bv) = bary_from_hash(hash_u(params.seed, i, 16));
        let (p, normal) = scalp.tris[face].sample(bu, bv);
        roots.push((p, normal, i, bu, bv));
    }

    roots
        .into_iter()
        .enumerate()
        .map(|(i, (p, normal, salt, _, _))| {
            shape_guide(p, normal, params, radius, salt.wrapping_add(i as u32))
        })
        .collect()
}

fn shape_guide(root: Vec3, normal: Vec3, params: &GroomParams, radius: f32, salt: u32) -> Guide {
    let n = normal.normalized();
    let (t, b) = basis(n);
    let h1 = u01(hash_u(params.seed, salt, 21));
    let crown = ((root.y - 0.0) / (radius * 1.15)).clamp(0.0, 1.0);
    let length = params.length * radius * lerp(0.72, 1.18, crown) * lerp(0.88, 1.12, h1);
    let hr = (root.x * root.x + root.z * root.z).sqrt();
    let whorl = if hr > radius * 0.08 {
        Vec3::new(-root.z, 0.0, root.x).normalized() * (hr / radius).min(1.0) * 0.22
    } else {
        Vec3::ZERO
    };
    let lean = t * signed_lane(params.seed, salt, 22) * 0.22
        + b * signed_lane(params.seed, salt, 23) * 0.22;
    let mut dir = (n + lean + whorl + Vec3::new(0.0, 0.04, -0.12)).normalized();
    let seg = length / (CPS as f32 - 1.0);
    let mut pts = [root; CPS];
    let mut p = root + n * (radius * 0.004);
    pts[0] = p;
    for i in 1..CPS {
        let u = i as f32 / (CPS as f32 - 1.0);
        let droop = params.gravity.clamp(0.0, 1.4) * u * u;
        let flow = Vec3::new(n.x * 0.05, -0.15, -0.28);
        dir = (dir * (1.0 - droop) + Vec3::new(0.0, -1.0, 0.0) * droop + flow * (0.18 * u))
            .normalized();
        p = p + dir * seg;
        pts[i] = p;
    }
    let phase = u01(hash_u(params.seed, salt, 24));
    Guide {
        rest: pts,
        anim: pts,
        root_normal: n,
        root_tangent: t,
        root_bitangent: b,
        length,
        clump: 0,
        phase,
    }
}

fn cluster_clumps(guides: &mut [Guide], k: usize, tight: f32, seed: u32) -> Vec<Clump> {
    let n = guides.len();
    let k = k.min(n).max(1);
    let mut seeds = vec![0usize];
    while seeds.len() < k {
        let mut best_i = 0;
        let mut best_d = -1.0_f32;
        for i in 0..n {
            let p = guides[i].rest[0];
            let d = seeds
                .iter()
                .map(|&s| (guides[s].rest[0] - p).length_sq())
                .fold(f32::MAX, f32::min);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        seeds.push(best_i);
    }
    let mut assign = vec![0u16; n];
    for i in 0..n {
        let p = guides[i].rest[0];
        let mut best = 0usize;
        let mut best_d = f32::MAX;
        for (s, &si) in seeds.iter().enumerate() {
            let d = (guides[si].rest[0] - p).length_sq();
            if d < best_d {
                best_d = d;
                best = s;
            }
        }
        assign[i] = best as u16;
        guides[i].clump = best as u16;
    }
    let mut clumps = Vec::with_capacity(k);
    for s in 0..k {
        let members: Vec<usize> = (0..n).filter(|&i| assign[i] as usize == s).collect();
        let driver = if members.is_empty() {
            seeds[s] as u16
        } else {
            let mut acc = Vec3::ZERO;
            for &i in &members {
                acc = acc + guides[i].rest[0];
            }
            acc = acc * (1.0 / members.len() as f32);
            members
                .iter()
                .copied()
                .min_by(|&a, &b| {
                    (guides[a].rest[0] - acc)
                        .length_sq()
                        .partial_cmp(&(guides[b].rest[0] - acc).length_sq())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap_or(seeds[s]) as u16
        };
        let phase = u01(hash_u(seed, s as u32, 31));
        let jitter = lerp(0.82, 1.0, u01(hash_u(seed, s as u32, 32)));
        clumps.push(Clump {
            driver,
            phase,
            tightness: (tight * jitter).clamp(0.0, 1.0),
            response: lerp(0.86, 1.0, u01(hash_u(seed, s as u32, 33))),
            count: 0,
        });
    }
    clumps
}

fn build_grid(guides: &[Guide]) -> (GridRef, Vec<i32>, Vec<i32>, Vec<u16>) {
    let mut lo = guides[0].rest[0];
    let mut hi = lo;
    for g in guides {
        lo = lo.min(g.rest[0]);
        hi = hi.max(g.rest[0]);
    }
    let ext = hi - lo;
    let span = ext.x.max(ext.y).max(ext.z).max(1e-3);
    let cell = (span / (guides.len() as f32).cbrt().max(1.0)).max(span / 16.0);
    let dim = [
        ((ext.x / cell).ceil() as i32 + 3).clamp(1, 64),
        ((ext.y / cell).ceil() as i32 + 3).clamp(1, 64),
        ((ext.z / cell).ceil() as i32 + 3).clamp(1, 64),
    ];
    let cells = (dim[0] * dim[1] * dim[2]) as usize;
    let mut head = vec![-1i32; cells];
    let mut next = vec![-1i32; guides.len()];
    let mut items = vec![0u16; guides.len()];
    let grid = GridRef {
        origin: lo - Vec3::new(cell, cell, cell),
        cell,
        dim,
    };
    for (i, g) in guides.iter().enumerate() {
        let c = cell_index(grid, g.rest[0]);
        items[i] = i as u16;
        next[i] = head[c];
        head[c] = i as i32;
    }
    (grid, head, next, items)
}

#[inline]
fn cell_index(grid: GridRef, p: Vec3) -> usize {
    let ix = ((p.x - grid.origin.x) / grid.cell).floor() as i32;
    let iy = ((p.y - grid.origin.y) / grid.cell).floor() as i32;
    let iz = ((p.z - grid.origin.z) / grid.cell).floor() as i32;
    let ix = ix.clamp(0, grid.dim[0] - 1);
    let iy = iy.clamp(0, grid.dim[1] - 1);
    let iz = iz.clamp(0, grid.dim[2] - 1);
    ((iz * grid.dim[1] + iy) * grid.dim[0] + ix) as usize
}

fn fill_instances(
    out: &mut [Instance],
    start: u32,
    scalp: &Scalp,
    guides: &[Guide],
    grid: GridRef,
    head: &[i32],
    next: &[i32],
    items: &[u16],
    params: &GroomParams,
) {
    let gcount = guides.len() as u16;
    let roots_at = |idx: usize| guides[idx].rest[0];
    for (k, slot) in out.iter_mut().enumerate() {
        let i = start + k as u32;
        let h0 = hash_u(params.seed, i, 1);
        let h1 = hash_u(params.seed, i, 2);
        let h2 = hash_u(params.seed, i, 3);
        let face = scalp.sample_face(u01(h0), u01(h1));
        let (bu, bv) = bary_from_hash(h2);
        let (pos, _n) = scalp.tris[face].sample(bu, bv);
        let (g0, g1, w0) = nearest_two(pos, roots_at, guides.len(), grid, head, next, items);
        let primary = g0.min(gcount.saturating_sub(1));
        let clump = guides[primary as usize].clump;
        let layer_r = u01(hash_u(params.seed, i, 4));
        let layer = if layer_r < 0.68 {
            LAYER_UNDER
        } else if layer_r < 0.90 {
            LAYER_AWN
        } else {
            LAYER_FLY
        };
        let (len_lo, len_hi, fr_lo, fr_hi, cu_lo, cu_hi, sp, width): (f32, f32, f32, f32, f32, f32, f32, f32) = match layer {
            LAYER_FLY => (1.02, 1.38, 0.55, 1.0, 0.15, 0.55, 1.0, 0.72),
            LAYER_AWN => (0.78, 1.08, 0.22, 0.55, 0.25, 0.85, 0.72, 1.0),
            _ => (0.40, 0.74, 0.06, 0.28, 0.08, 0.4, 0.38, 0.78),
        };
        let u_l = u01(hash_u(params.seed, i, 5));
        let u_f = u01(hash_u(params.seed, i, 6));
        let u_c = u01(hash_u(params.seed, i, 7));
        let length = lerp(len_lo, len_hi, u_l);
        let frizz = lerp(fr_lo, fr_hi, u_f) * params.fluff.clamp(0.0, 1.5);
        let curl = lerp(cu_lo, cu_hi, u_c) * params.curl.clamp(0.0, 1.5);
        let freq = lerp(1.6, 6.2, u01(hash_u(params.seed, i, 8)));
        *slot = Instance {
            face: face as u32,
            bary_u: bu,
            bary_v: bv,
            guide0: primary,
            guide1: g1.min(gcount.saturating_sub(1)),
            clump,
            length_q: pack_len(length),
            seed: hash_u(params.seed, i, 9) as u32,
            weight0: q8(w0),
            layer,
            width_q: q8(width.clamp(0.0, 1.0)),
            frizz_q: q8(frizz.clamp(0.0, 1.0)),
            curl_q: q8(curl.clamp(0.0, 1.0)),
            azimuth_q: q8(u01(hash_u(params.seed, i, 10))),
            spread_q: q8(sp.clamp(0.0, 1.0)),
            freq_q: q8(((freq - 1.6) / (6.2 - 1.6)).clamp(0.0, 1.0)),
            pad: 0,
        };
    }
}

fn nearest_two(
    p: Vec3,
    root_at: impl Fn(usize) -> Vec3,
    guide_count: usize,
    grid: GridRef,
    head: &[i32],
    next: &[i32],
    items: &[u16],
) -> (u16, u16, f32) {
    let mut best_i = 0u16;
    let mut best_d = f32::MAX;
    let mut second_i = 0u16;
    let mut second_d = f32::MAX;
    let mut found = 0u32;
    let base_ix = ((p.x - grid.origin.x) / grid.cell).floor() as i32;
    let base_iy = ((p.y - grid.origin.y) / grid.cell).floor() as i32;
    let base_iz = ((p.z - grid.origin.z) / grid.cell).floor() as i32;
    let mut radius = 1i32;
    while found < 2 && radius <= 6 {
        let r = radius;
        for dz in -r..=r {
            for dy in -r..=r {
                for dx in -r..=r {
                    if radius > 1 && dx.abs() < r && dy.abs() < r && dz.abs() < r {
                        continue;
                    }
                    let ix = base_ix + dx;
                    let iy = base_iy + dy;
                    let iz = base_iz + dz;
                    if ix < 0 || iy < 0 || iz < 0 || ix >= grid.dim[0] || iy >= grid.dim[1] || iz >= grid.dim[2]
                    {
                        continue;
                    }
                    let cell = ((iz * grid.dim[1] + iy) * grid.dim[0] + ix) as usize;
                    let mut node = head[cell];
                    while node >= 0 {
                        let idx = items[node as usize] as usize;
                        let d = (root_at(idx) - p).length_sq();
                        found += 1;
                        if d < best_d {
                            second_d = best_d;
                            second_i = best_i;
                            best_d = d;
                            best_i = idx as u16;
                        } else if d < second_d && idx as u16 != best_i {
                            second_d = d;
                            second_i = idx as u16;
                        }
                        node = next[node as usize];
                    }
                }
            }
        }
        radius += 1;
    }
    if found == 0 {
        let mut best_i = 0u16;
        let mut best_d = f32::MAX;
        let mut second_i = 0u16;
        let mut second_d = f32::MAX;
        for idx in 0..guide_count {
            let d = (root_at(idx) - p).length_sq();
            if d < best_d {
                second_d = best_d;
                second_i = best_i;
                best_d = d;
                best_i = idx as u16;
            } else if d < second_d {
                second_d = d;
                second_i = idx as u16;
            }
        }
        if guide_count <= 1 {
            return (0, 0, 1.0);
        }
        let inv0 = 1.0 / (best_d.sqrt() + 1e-4);
        let inv1 = 1.0 / (second_d.sqrt() + 1e-4);
        return (best_i, second_i, (inv0 / (inv0 + inv1)).clamp(0.5, 1.0));
    }
    if second_d == f32::MAX {
        return (best_i, best_i, 1.0);
    }
    let inv0 = 1.0 / (best_d.sqrt() + 1e-4);
    let inv1 = 1.0 / (second_d.sqrt() + 1e-4);
    let w = inv0 / (inv0 + inv1);
    (best_i, second_i, w.clamp(0.5, 1.0))
}

#[inline]
fn bary_from_hash(h: u64) -> (u16, u16) {
    let mut u = u01(h);
    let mut v = u01(h.rotate_left(21));
    if u + v > 1.0 {
        u = 1.0 - u;
        v = 1.0 - v;
    }
    (q16(u), q16(v))
}

#[inline]
fn signed_lane(seed: u32, i: u32, lane: u32) -> f32 {
    u01(hash_u(seed, i, lane)) * 2.0 - 1.0
}

#[inline]
pub fn pack_len(v: f32) -> u16 {
    q16(((v - 0.25) / 1.30).clamp(0.0, 1.0))
}

#[inline]
pub fn unpack_len(q: u16) -> f32 {
    0.25 + uq16(q) * 1.30
}

#[inline]
pub fn unpack_freq(q: u8) -> f32 {
    lerp(1.6, 6.2, uq8(q))
}
