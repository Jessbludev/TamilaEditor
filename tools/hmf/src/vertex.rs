//! Vértice de 24 bytes, listo para subir a GPU.

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// xyz snorm16 en el AABB del mesh; w = signo de tangente (0 = sin tangente).
    pub pos: [i16; 4],
    /// Normal y tangente octaédricas, snorm8.
    pub normal: [i8; 2],
    pub tangent: [i8; 2],
    /// unorm16 en el rango UV del mesh (f16 pierde ~1 texel en 2K).
    pub uv: [u16; 2],
    pub joints: [u8; 4],
    /// unorm8, suman 255.
    pub weights: [u8; 4],
}
const _: () = assert!(size_of::<Vertex>() == 24);

impl Vertex {
    pub fn write(&self, o: &mut Vec<u8>) {
        for v in self.pos { o.extend_from_slice(&v.to_le_bytes()); }
        for v in self.normal.into_iter().chain(self.tangent) { o.push(v as u8); }
        for v in self.uv { o.extend_from_slice(&v.to_le_bytes()); }
        o.extend_from_slice(&self.joints);
        o.extend_from_slice(&self.weights);
    }
}

pub fn snorm16(v: f32) -> i16 { (v.clamp(-1.0, 1.0) * 32767.0).round() as i16 }
pub fn unorm16(v: f32) -> u16 { (v.clamp(0.0, 1.0) * 65535.0).round() as u16 }

pub fn oct_encode(n: [f32; 3]) -> [i8; 2] {
    let s = (n[0].abs() + n[1].abs() + n[2].abs()).max(1e-8);
    let (mut x, mut y) = (n[0] / s, n[1] / s);
    if n[2] < 0.0 {
        (x, y) = ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum());
    }
    [(x * 127.0).round() as i8, (y * 127.0).round() as i8]
}

pub fn oct_decode(e: [i8; 2]) -> [f32; 3] {
    let (mut x, mut y) = (e[0] as f32 / 127.0, e[1] as f32 / 127.0);
    let z = 1.0 - x.abs() - y.abs();
    if z < 0.0 {
        (x, y) = ((1.0 - y.abs()) * x.signum(), (1.0 - x.abs()) * y.signum());
    }
    let l = (x * x + y * y + z * z).sqrt();
    [x / l, y / l, z / l]
}

/// Cuantiza pesos conservando suma exacta 255.
pub fn weights8(w: [f32; 4]) -> [u8; 4] {
    let w = w.map(|v| v.max(0.0));
    let sum: f32 = w.iter().sum();
    if sum <= 0.0 { return [255, 0, 0, 0]; }
    let s = w.map(|v| v / sum * 255.0);
    let mut q = s.map(|v| v.floor() as u8);
    let mut order = [0, 1, 2, 3];
    order.sort_by(|&a, &b| s[b].fract().total_cmp(&s[a].fract()));
    let left = 255 - q.iter().map(|&v| v as u32).sum::<u32>();
    for &i in order.iter().take(left as usize) { q[i] += 1; }
    q
}
