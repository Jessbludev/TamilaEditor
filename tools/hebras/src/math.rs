//! Aritmética vec3 sin alloc. El bucle caliente es FMA, producto cruzado y un seno.

use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    pub const X: Self = Self { x: 1.0, y: 0.0, z: 0.0 };
    pub const Y: Self = Self { x: 0.0, y: 1.0, z: 0.0 };
    pub const Z: Self = Self { x: 0.0, y: 0.0, z: 1.0 };

    #[inline(always)]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline(always)]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline(always)]
    pub fn cross(self, o: Self) -> Self {
        Self {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }

    #[inline(always)]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline(always)]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline(always)]
    pub fn normalized(self) -> Self {
        let l = self.length();
        if l > 1e-8 {
            self * (1.0 / l)
        } else {
            Self::Y
        }
    }

    #[inline(always)]
    pub fn normalized_or(self, fallback: Self) -> Self {
        let l = self.length();
        if l > 1e-8 {
            self * (1.0 / l)
        } else {
            fallback
        }
    }

    #[inline(always)]
    pub fn lerp(self, o: Self, t: f32) -> Self {
        self + (o - self) * t
    }

    #[inline(always)]
    pub fn min(self, o: Self) -> Self {
        Self::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }

    #[inline(always)]
    pub fn max(self, o: Self) -> Self {
        Self::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;
    #[inline(always)]
    fn mul(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
}

#[inline(always)]
pub fn smoother(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

#[inline(always)]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Marco estable a partir de una normal. T y B son tangentes ortonormales.
#[inline]
pub fn basis(normal: Vec3) -> (Vec3, Vec3) {
    let n = normal.normalized();
    let helper = if n.y.abs() < 0.92 { Vec3::Y } else { Vec3::X };
    let t = n.cross(helper).normalized();
    let b = t.cross(n).normalized();
    (t, b)
}

/// SplitMix64. Entero puro: el fenotipo de la hebra i sale de aquí, sin tabla.
#[inline(always)]
pub fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

#[inline(always)]
pub fn hash_u(seed: u32, i: u32, lane: u32) -> u64 {
    let x = (seed as u64)
        ^ (i as u64).wrapping_mul(0xD1B54A32D192ED03)
        ^ (lane as u64).wrapping_mul(0x94D049BB133111EB);
    splitmix(x)
}

#[inline(always)]
pub fn u01(h: u64) -> f32 {
    ((h >> 40) as u32 as f32) * (1.0 / 16_777_216.0)
}

#[inline(always)]
pub fn signed(h: u64) -> f32 {
    u01(h) * 2.0 - 1.0
}

#[inline(always)]
pub fn q8(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

#[inline(always)]
pub fn uq8(q: u8) -> f32 {
    q as f32 * (1.0 / 255.0)
}

#[inline(always)]
pub fn q16(x: f32) -> u16 {
    (x.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

#[inline(always)]
pub fn uq16(q: u16) -> f32 {
    q as f32 * (1.0 / 65535.0)
}

/// Catmull-Rom uniforme entre p1 y p2. Índices se recortan fuera.
#[inline]
pub fn sample_catmull(pts: &[Vec3], u: f32) -> Vec3 {
    let n = pts.len();
    if n == 0 {
        return Vec3::ZERO;
    }
    if n == 1 {
        return pts[0];
    }
    let x = u.clamp(0.0, 1.0) * (n - 1) as f32;
    let i = (x.floor() as usize).min(n - 2);
    let t = x - i as f32;
    let p0 = pts[i.saturating_sub(1)];
    let p1 = pts[i];
    let p2 = pts[i + 1];
    let p3 = pts[(i + 2).min(n - 1)];
    let t2 = t * t;
    let t3 = t2 * t;
    let a = p1 * 2.0;
    let b = (p2 - p0) * t;
    let c = (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2;
    let d = (p1 * 3.0 - p0 + p3 - p2 * 3.0) * t3;
    (a + b + c + d) * 0.5
}

/// Volcado de vectores de prueba para la puerta de paridad (CLI `hebras vectors`).
pub fn parity_vectors(seed: u32, count: u32) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..count {
        for lane in [1u32, 3, 9] {
            let h = hash_u(seed, i, lane);
            out.push(format!("{i} {lane} {h} {}", u01(h)));
        }
    }
    for v in [0u64, 1, 0x9E37_79B9_7F4A_7C15, 12_345_678_901_234_567_890] {
        out.push(format!("sm {v} {}", splitmix(v)));
    }
    out
}
