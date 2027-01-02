//! Deformación de guías. El coste es O(G · C), no O(hebras).
//! Las hebras no se tocan aquí: heredan el delta cuando se evalúan.

use crate::groom::{Groom, CPS};
use crate::math::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct Deform {
    /// Mezcla de la dirección de reposo hacia `wind_dir`. 0 = reposo.
    pub bend: f32,
    /// Amplitud del viento, en las mismas unidades que `bend`.
    pub wind: f32,
    /// Ciclos por unidad de tiempo.
    pub wind_freq: f32,
    pub time: f32,
    /// 1 = congelado en el reposo. 0 = obedece curva y viento.
    pub stiffness: f32,
    /// 1 = todo el grupo comparte fase. 0 = cada guía va a su aire.
    pub group_lock: f32,
    pub wind_dir: Vec3,
}

impl Default for Deform {
    fn default() -> Self {
        Self {
            bend: 0.18,
            wind: 0.22,
            wind_freq: 0.33,
            time: 0.0,
            stiffness: 0.22,
            group_lock: 0.84,
            wind_dir: Vec3::new(1.0, 0.0, 0.12),
        }
    }
}

pub fn deform_guides(groom: &mut Groom, d: &Deform) {
    let wind_dir = d.wind_dir.normalized_or(Vec3::X);
    let stiff = d.stiffness.clamp(0.0, 1.0);
    let lock = d.group_lock.clamp(0.0, 1.0);
    let n = groom.guides.len();
    for gi in 0..n {
        let clump_i = groom.guides[gi].clump as usize;
        let clump = groom.clumps.get(clump_i).copied().unwrap_or(groom.clumps[0]);
        let phase = crate::math::lerp(groom.guides[gi].phase, clump.phase, lock);
        let t = d.time * d.wind_freq;
        let signal = d.wind
            * ((t * std::f32::consts::TAU + phase * std::f32::consts::TAU).sin() * 0.75
                + (t * 2.13 * std::f32::consts::TAU + phase * 3.1).sin() * 0.25);
        let amount = (d.bend + signal) * (1.0 - stiff) * clump.response;
        let g = &mut groom.guides[gi];
        g.anim[0] = g.rest[0];
        for i in 1..CPS {
            let u = i as f32 / (CPS as f32 - 1.0);
            let env = u * u;
            let rest_seg = g.rest[i] - g.rest[i - 1];
            let seg_len = rest_seg.length().max(1e-6);
            let rest_dir = rest_seg * (1.0 / seg_len);
            let bent = (rest_dir + wind_dir * amount).normalized();
            let dir = rest_dir.lerp(bent, env).normalized();
            g.anim[i] = g.anim[i - 1] + dir * seg_len;
        }
    }
}
