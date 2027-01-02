//! Superficie de emisión. El muestreo de raíces es O(1) con el método de alias de Vose.

use crate::json::{self, Json};
use crate::math::Vec3;

#[derive(Clone, Debug)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub vn: [Vec3; 3],
    pub area: f32,
}

impl Tri {
    pub fn from_positions(p: [Vec3; 3], vn: [Vec3; 3]) -> Option<Self> {
        let cr = (p[1] - p[0]).cross(p[2] - p[0]);
        let area = cr.length() * 0.5;
        if area < 1e-10 {
            return None;
        }
        let vn = [
            vn[0].normalized(),
            vn[1].normalized(),
            vn[2].normalized(),
        ];
        Some(Self { p, vn, area })
    }

    #[inline]
    pub fn sample(&self, bu: u16, bv: u16) -> (Vec3, Vec3) {
        let mut u = bu as f32 * (1.0 / 65535.0);
        let mut v = bv as f32 * (1.0 / 65535.0);
        let mut w = 1.0 - u - v;
        if w < 0.0 {
            let s = u + v;
            if s > 1e-8 {
                u /= s;
                v /= s;
            }
            w = 0.0;
        }
        let pos = self.p[0] * w + self.p[1] * u + self.p[2] * v;
        let n = (self.vn[0] * w + self.vn[1] * u + self.vn[2] * v).normalized();
        (pos, n)
    }
}

#[derive(Clone, Debug)]
pub struct Scalp {
    pub tris: Vec<Tri>,
    /// Probabilidad de quedarse en el cubo i. Junto con `alias`, muestra en O(1).
    pub prob: Vec<f32>,
    pub alias: Vec<u32>,
    pub total_area: f32,
    pub center: Vec3,
    /// Elipsoide analítico (centro + radios) para un empujón de colisión barato.
    pub ellipsoid: Option<(Vec3, Vec3)>,
}

impl Scalp {
    pub fn from_tris(tris: Vec<Tri>, ellipsoid: Option<(Vec3, Vec3)>) -> Self {
        let total_area = tris.iter().map(|t| t.area).sum::<f32>().max(1e-8);
        let (prob, alias) = build_alias(&tris, total_area);
        let mut acc = Vec3::ZERO;
        let mut w = 0.0;
        for t in &tris {
            let c = (t.p[0] + t.p[1] + t.p[2]) * (1.0 / 3.0);
            acc = acc + c * t.area;
            w += t.area;
        }
        let center = acc * (1.0 / w.max(1e-8));
        Self {
            tris,
            prob,
            alias,
            total_area,
            center,
            ellipsoid,
        }
    }

    /// Cara uniforme en área. `u` y `v` son [0, 1).
    #[inline]
    pub fn sample_face(&self, u: f32, v: f32) -> usize {
        let n = self.tris.len();
        if n == 0 {
            return 0;
        }
        let i = ((u.clamp(0.0, 0.999999) * n as f32) as usize).min(n - 1);
        let y = v.clamp(0.0, 0.999999);
        if y < self.prob[i] {
            i
        } else {
            self.alias[i] as usize
        }
    }
}

fn build_alias(tris: &[Tri], total: f32) -> (Vec<f32>, Vec<u32>) {
    let n = tris.len().max(1);
    let mut prob = vec![0.0_f32; n];
    let mut alias = vec![0_u32; n];
    if tris.is_empty() {
        return (prob, alias);
    }
    let mut small = Vec::new();
    let mut large = Vec::new();
    let scale = n as f32 / total;
    for (i, t) in tris.iter().enumerate() {
        prob[i] = t.area * scale;
        if prob[i] < 1.0 {
            small.push(i);
        } else {
            large.push(i);
        }
    }
    while let (Some(s), Some(l)) = (small.pop(), large.pop()) {
        alias[s] = l as u32;
        prob[l] = (prob[l] + prob[s]) - 1.0;
        if prob[l] < 1.0 {
            small.push(l);
        } else {
            large.push(l);
        }
    }
    for i in small {
        prob[i] = 1.0;
    }
    for i in large {
        prob[i] = 1.0;
    }
    (prob, alias)
}

/// Cuero cabelludo elipsoidal. Recorta la cara para que no nazca barba.
pub fn ellipsoid_scalp(rx: f32, ry: f32, rz: f32, stacks: usize, slices: usize) -> Scalp {
    let stacks = stacks.max(4);
    let slices = slices.max(6);
    let mut verts = Vec::with_capacity((stacks + 1) * (slices + 1));
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * std::f32::consts::PI;
        let sp = phi.sin();
        let cp = phi.cos();
        for j in 0..=slices {
            let u = j as f32 / slices as f32;
            let theta = u * std::f32::consts::TAU;
            let st = theta.sin();
            let ct = theta.cos();
            let p = Vec3::new(rx * sp * ct, ry * cp, rz * sp * st);
            let n = Vec3::new(p.x / (rx * rx), p.y / (ry * ry), p.z / (rz * rz)).normalized();
            verts.push((p, n));
        }
    }
    let mut tris = Vec::new();
    let row = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = i * row + j;
            let b = a + row;
            let c = a + 1;
            let d = b + 1;
            push_if_scalp(&mut tris, &verts, a, c, b, rx, ry, rz);
            push_if_scalp(&mut tris, &verts, c, d, b, rx, ry, rz);
        }
    }
    if tris.is_empty() {
        // Respaldo: casquete superior sin recorte.
        for i in 0..stacks / 2 {
            for j in 0..slices {
                let a = i * row + j;
                let b = a + row;
                let c = a + 1;
                let d = b + 1;
                if let Some(t) = Tri::from_positions(
                    [verts[a].0, verts[c].0, verts[b].0],
                    [verts[a].1, verts[c].1, verts[b].1],
                ) {
                    tris.push(t);
                }
                if let Some(t) = Tri::from_positions(
                    [verts[c].0, verts[d].0, verts[b].0],
                    [verts[c].1, verts[d].1, verts[b].1],
                ) {
                    tris.push(t);
                }
            }
        }
    }
    Scalp::from_tris(tris, Some((Vec3::ZERO, Vec3::new(rx, ry, rz))))
}

fn push_if_scalp(
    tris: &mut Vec<Tri>,
    verts: &[(Vec3, Vec3)],
    i0: usize,
    i1: usize,
    i2: usize,
    rx: f32,
    ry: f32,
    rz: f32,
) {
    let p0 = verts[i0].0;
    let p1 = verts[i1].0;
    let p2 = verts[i2].0;
    let c = (p0 + p1 + p2) * (1.0 / 3.0);
    let n = Vec3::new(c.x / (rx * rx), c.y / (ry * ry), c.z / (rz * rz)).normalized();
    // Casquete: por encima de las orejas. Recorte frontal suave (cara).
    let scalp = c.y > ry * 0.02;
    let face = c.z > rz * 0.18 && c.y < ry * 0.46 && n.z > 0.45;
    if scalp && !face {
        if let Some(t) = Tri::from_positions([p0, p1, p2], [verts[i0].1, verts[i1].1, verts[i2].1])
        {
            tris.push(t);
        }
    }
}

/// Plano de pruebas: normales alineadas, para medir el movimiento de grupo.
pub fn plane_scalp(width: f32, depth: f32, div: usize) -> Scalp {
    let div = div.max(1);
    let mut tris = Vec::new();
    for y in 0..div {
        for x in 0..div {
            let fx = |i: usize| -width * 0.5 + width * (i as f32 / div as f32);
            let fz = |j: usize| -depth * 0.5 + depth * (j as f32 / div as f32);
            let p = |i, j| Vec3::new(fx(i), 0.0, fz(j));
            let n = Vec3::Y;
            let a = p(x, y);
            let b = p(x + 1, y);
            let c = p(x, y + 1);
            let d = p(x + 1, y + 1);
            if let Some(t) = Tri::from_positions([a, b, c], [n, n, n]) {
                tris.push(t);
            }
            if let Some(t) = Tri::from_positions([b, d, c], [n, n, n]) {
                tris.push(t);
            }
        }
    }
    Scalp::from_tris(tris, None)
}

/// Empuja un punto fuera del elipsoide. O(1), sin malla.
#[inline]
pub fn push_ellipsoid(p: Vec3, center: Vec3, radii: Vec3, margin: f32) -> Vec3 {
    let q = Vec3::new(
        (p.x - center.x) / radii.x.max(1e-4),
        (p.y - center.y) / radii.y.max(1e-4),
        (p.z - center.z) / radii.z.max(1e-4),
    );
    let m = q.length();
    let limit = 1.0 + margin;
    if m < limit && m > 1e-6 {
        let s = limit / m;
        Vec3::new(
            center.x + (p.x - center.x) * s,
            center.y + (p.y - center.y) * s,
            center.z + (p.z - center.z) * s,
        )
    } else {
        p
    }
}

/// El cuero como dato. El motor lo escribe y el visor lo lee: asi los dos
/// lados usan la MISMA malla, la misma tabla de alias y el mismo pelo.
/// El visor no vuelve a construir la malla, que es donde Rust (libm) y el
/// espejo TS (V8) se separaban por el ultimo bit de un seno.
pub fn to_json(scalp: &Scalp) -> Json {
    let mut doc = Json::object();
    doc.insert("version", json::num_i(1));
    match scalp.ellipsoid {
        Some((c, r)) => {
            let mut e = Json::array();
            for v in [c.x, c.y, c.z, r.x, r.y, r.z] {
                e.push(json::num_f(v as f64));
            }
            doc.insert("ellipsoid", e);
        }
        None => doc.insert("ellipsoid", Json::Null),
    }
    doc.insert("tris", json::num_i(scalp.tris.len() as i64));
    let mut pos = Json::array();
    let mut nrm = Json::array();
    for t in &scalp.tris {
        for p in &t.p {
            pos.push(json::num_f(p.x as f64));
            pos.push(json::num_f(p.y as f64));
            pos.push(json::num_f(p.z as f64));
        }
        for n in &t.vn {
            nrm.push(json::num_f(n.x as f64));
            nrm.push(json::num_f(n.y as f64));
            nrm.push(json::num_f(n.z as f64));
        }
    }
    doc.insert("positions", pos);
    doc.insert("normals", nrm);
    doc
}

/// Lee el cuero del fichero. Las areas se recalculan con la misma aritmetica
/// que en la generacion, asi que la tabla de alias queda identica.
pub fn from_json(doc: &Json) -> Result<Scalp, String> {
    let count = doc.get("tris").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
    let pos = doc
        .get("positions")
        .and_then(|v| v.as_array())
        .ok_or("el cuero no trae posiciones")?;
    let nrm = doc
        .get("normals")
        .and_then(|v| v.as_array())
        .ok_or("el cuero no trae normales")?;
    if pos.len() != count * 9 || nrm.len() != count * 9 {
        return Err("el cuero no cuadra con el numero de caras".into());
    }
    let mut tris = Vec::with_capacity(count);
    for t in 0..count {
        let mut p = [Vec3::ZERO; 3];
        let mut vn = [Vec3::ZERO; 3];
        for k in 0..3 {
            let o = (t * 3 + k) * 3;
            p[k] = Vec3::new(
                pos[o].as_f64().unwrap_or(0.0) as f32,
                pos[o + 1].as_f64().unwrap_or(0.0) as f32,
                pos[o + 2].as_f64().unwrap_or(0.0) as f32,
            );
            vn[k] = Vec3::new(
                nrm[o].as_f64().unwrap_or(0.0) as f32,
                nrm[o + 1].as_f64().unwrap_or(0.0) as f32,
                nrm[o + 2].as_f64().unwrap_or(0.0) as f32,
            );
        }
        if let Some(tri) = Tri::from_positions(p, vn) {
            tris.push(tri);
        }
    }
    let ellipsoid = match doc.get("ellipsoid").and_then(|v| v.as_array()) {
        Some(v) if v.len() == 6 => Some((
            Vec3::new(v[0].as_f64().unwrap_or(0.0) as f32, v[1].as_f64().unwrap_or(0.0) as f32, v[2].as_f64().unwrap_or(0.0) as f32),
            Vec3::new(v[3].as_f64().unwrap_or(1.0) as f32, v[4].as_f64().unwrap_or(1.0) as f32, v[5].as_f64().unwrap_or(1.0) as f32),
        )),
        _ => None,
    };
    Ok(Scalp::from_tris(tris, ellipsoid))
}
