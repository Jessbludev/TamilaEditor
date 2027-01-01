//! Contenedor HEBRAS1. Pensado para mmap: la tabla de hebras es un slice alineado.

use crate::groom::{Clump, Guide, Groom, Instance, CPS, INSTANCE_BYTES};
use crate::math::Vec3;
use crate::scalp::{Scalp, Tri};
use std::io::{self, Write};

pub const MAGIC: &[u8; 8] = b"HEBRAS1\0";
pub const HEADER_SIZE: usize = 128;
pub const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub strands: u32,
    pub guides: u32,
    pub clumps: u32,
    pub cps: u32,
    pub seed: u32,
    pub length: f32,
    pub gravity: f32,
    pub fluff: f32,
    pub clump_tight: f32,
    pub spread: f32,
    pub curl: f32,
    pub radius: f32,
    pub scalp_tris: u32,
    pub off_scalp: u32,
    pub off_guides: u32,
    pub off_clumps: u32,
    pub off_instances: u32,
}

pub fn write_groom(groom: &Groom) -> Vec<u8> {
    let mut buf = Vec::with_capacity(estimate_bytes(
        groom.instances.len() as u32,
        groom.guides.len() as u32,
        groom.clumps.len() as u32,
        groom.scalp.tris.len() as u32,
    ) as usize);
    write_groom_to(&mut buf, groom).expect("vec write");
    buf
}

pub fn estimate_bytes(strands: u32, guides: u32, clumps: u32, tris: u32) -> u64 {
    let scalp = 4 + tris as u64 * (72 + 4);
    let guides_b = guides as u64 * guide_stride() as u64;
    let clumps_b = clumps as u64 * clump_stride() as u64;
    // Relleno de alineación, como mucho 31 bytes antes de la tabla.
    128 + scalp + guides_b + clumps_b + 32 + strands as u64 * INSTANCE_BYTES as u64
}

fn guide_stride() -> usize {
    // u16 clump + u16 pad + f32 phase + f32 length + 3*3 f32 frames + 2*CPS*3 f32
    2 + 2 + 4 + 4 + 36 + 36 + CPS * 12 * 2
}

fn clump_stride() -> usize {
    2 + 2 + 4 + 4 + 4 + 4
}

pub fn write_groom_to<W: Write>(w: &mut W, groom: &Groom) -> io::Result<()> {
    let mut header = vec![0u8; HEADER_SIZE];
    header[0..8].copy_from_slice(MAGIC);
    // Offsets se rellenan tras conocerlos. Escribimos primero el cuerpo en un buffer.
    let mut body = Vec::new();
    let off_scalp = HEADER_SIZE as u32;
    put_u32(&mut body, groom.scalp.tris.len() as u32);
    for t in &groom.scalp.tris {
        for p in &t.p {
            put_vec3(&mut body, *p);
        }
        for n in &t.vn {
            put_vec3(&mut body, *n);
        }
        put_f32(&mut body, t.area);
    }
    let off_guides = (HEADER_SIZE + body.len()) as u32;
    for g in &groom.guides {
        put_u16(&mut body, g.clump);
        put_u16(&mut body, 0);
        put_f32(&mut body, g.phase);
        put_f32(&mut body, g.length);
        put_vec3(&mut body, g.root_normal);
        put_vec3(&mut body, g.root_tangent);
        put_vec3(&mut body, g.root_bitangent);
        for p in &g.rest {
            put_vec3(&mut body, *p);
        }
        for p in &g.anim {
            put_vec3(&mut body, *p);
        }
    }
    let off_clumps = (HEADER_SIZE + body.len()) as u32;
    for c in &groom.clumps {
        put_u16(&mut body, c.driver);
        put_u16(&mut body, 0);
        put_f32(&mut body, c.phase);
        put_f32(&mut body, c.tightness);
        put_f32(&mut body, c.response);
        put_u32(&mut body, c.count);
    }
    while (HEADER_SIZE + body.len()) % 4 != 0 {
        body.push(0);
    }
    let off_instances = (HEADER_SIZE + body.len()) as u32;
    for inst in &groom.instances {
        put_instance(&mut body, inst);
    }

    put_u32_at(&mut header, 8, VERSION);
    put_u32_at(&mut header, 12, 0);
    put_u32_at(&mut header, 16, groom.instances.len() as u32);
    put_u32_at(&mut header, 20, groom.guides.len() as u32);
    put_u32_at(&mut header, 24, groom.clumps.len() as u32);
    put_u32_at(&mut header, 28, CPS as u32);
    put_u32_at(&mut header, 32, groom.params.seed);
    put_f32_at(&mut header, 36, groom.params.length);
    put_f32_at(&mut header, 40, groom.params.gravity);
    put_f32_at(&mut header, 44, groom.params.fluff);
    put_f32_at(&mut header, 48, groom.params.clump_tight);
    put_f32_at(&mut header, 52, groom.params.spread);
    put_f32_at(&mut header, 56, groom.params.curl);
    put_f32_at(&mut header, 60, groom.radius);
    put_u32_at(&mut header, 64, groom.scalp.tris.len() as u32);
    put_u32_at(&mut header, 68, off_scalp);
    put_u32_at(&mut header, 72, off_guides);
    put_u32_at(&mut header, 76, off_clumps);
    put_u32_at(&mut header, 80, off_instances);
    put_u32_at(&mut header, 84, INSTANCE_BYTES as u32);

    w.write_all(&header)?;
    w.write_all(&body)?;
    Ok(())
}

pub fn read_header(bytes: &[u8]) -> Result<Header, String> {
    if bytes.len() < HEADER_SIZE {
        return Err("archivo demasiado corto".into());
    }
    if &bytes[0..8] != MAGIC {
        return Err("magic HEBRAS1 no coincide".into());
    }
    let version = get_u32(bytes, 8);
    if version != VERSION {
        return Err(format!("versión {version} no soportada"));
    }
    Ok(Header {
        strands: get_u32(bytes, 16),
        guides: get_u32(bytes, 20),
        clumps: get_u32(bytes, 24),
        cps: get_u32(bytes, 28),
        seed: get_u32(bytes, 32),
        length: get_f32(bytes, 36),
        gravity: get_f32(bytes, 40),
        fluff: get_f32(bytes, 44),
        clump_tight: get_f32(bytes, 48),
        spread: get_f32(bytes, 52),
        curl: get_f32(bytes, 56),
        radius: get_f32(bytes, 60),
        scalp_tris: get_u32(bytes, 64),
        off_scalp: get_u32(bytes, 68),
        off_guides: get_u32(bytes, 72),
        off_clumps: get_u32(bytes, 76),
        off_instances: get_u32(bytes, 80),
    })
}

/// Vista sin copia de la tabla de hebras. El offset tiene que estar alineado a 4.
pub fn instances_view(bytes: &[u8]) -> Result<&[Instance], String> {
    let h = read_header(bytes)?;
    let off = h.off_instances as usize;
    let bytes_needed = h.strands as usize * INSTANCE_BYTES;
    if off % std::mem::align_of::<Instance>() != 0 {
        return Err("tabla de hebras desalineada".into());
    }
    if off + bytes_needed > bytes.len() {
        return Err("tabla de hebras truncada".into());
    }
    let ptr = unsafe { bytes.as_ptr().add(off) as *const Instance };
    if ptr as usize % std::mem::align_of::<Instance>() != 0 {
        return Err("alineación de instancia".into());
    }
    Ok(unsafe { std::slice::from_raw_parts(ptr, h.strands as usize) })
}

pub fn read_groom(bytes: &[u8]) -> Result<Groom, String> {
    let h = read_header(bytes)?;
    if h.cps as usize != CPS {
        return Err("número de puntos de control inesperado".into());
    }
    let mut o = h.off_scalp as usize;
    if o + 4 > bytes.len() {
        return Err("cuero truncado".into());
    }
    let tri_count = get_u32(bytes, o) as usize;
    o += 4;
    let mut tris = Vec::with_capacity(tri_count);
    for _ in 0..tri_count {
        let mut p = [Vec3::ZERO; 3];
        let mut vn = [Vec3::ZERO; 3];
        for k in 0..3 {
            p[k] = get_vec3(bytes, o);
            o += 12;
        }
        for k in 0..3 {
            vn[k] = get_vec3(bytes, o);
            o += 12;
        }
        let area = get_f32(bytes, o);
        o += 4;
        tris.push(Tri { p, vn, area });
    }
    let scalp = Scalp::from_tris(tris, None);
    o = h.off_guides as usize;
    let mut guides = Vec::with_capacity(h.guides as usize);
    for _ in 0..h.guides {
        let clump = get_u16(bytes, o);
        o += 4; // clump + pad
        let phase = get_f32(bytes, o);
        o += 4;
        let length = get_f32(bytes, o);
        o += 4;
        let root_normal = get_vec3(bytes, o);
        o += 12;
        let root_tangent = get_vec3(bytes, o);
        o += 12;
        let root_bitangent = get_vec3(bytes, o);
        o += 12;
        let mut rest = [Vec3::ZERO; CPS];
        let mut anim = [Vec3::ZERO; CPS];
        for k in 0..CPS {
            rest[k] = get_vec3(bytes, o);
            o += 12;
        }
        for k in 0..CPS {
            anim[k] = get_vec3(bytes, o);
            o += 12;
        }
        guides.push(Guide {
            rest,
            anim,
            root_normal,
            root_tangent,
            root_bitangent,
            length,
            clump,
            phase,
        });
    }
    o = h.off_clumps as usize;
    let mut clumps = Vec::with_capacity(h.clumps as usize);
    for _ in 0..h.clumps {
        let driver = get_u16(bytes, o);
        o += 4;
        let phase = get_f32(bytes, o);
        o += 4;
        let tightness = get_f32(bytes, o);
        o += 4;
        let response = get_f32(bytes, o);
        o += 4;
        let count = get_u32(bytes, o);
        o += 4;
        clumps.push(Clump {
            driver,
            phase,
            tightness,
            response,
            count,
        });
    }
    let instances = instances_view(bytes)?.to_vec();
    let params = crate::groom::GroomParams {
        seed: h.seed,
        guides: h.guides,
        clumps: h.clumps,
        strands: h.strands,
        length: h.length,
        gravity: h.gravity,
        fluff: h.fluff,
        clump_tight: h.clump_tight,
        spread: h.spread,
        curl: h.curl,
    };
    Ok(Groom {
        scalp,
        guides,
        clumps,
        instances,
        params,
        radius: h.radius,
    })
}

fn put_instance(buf: &mut Vec<u8>, inst: &Instance) {
    put_u32(buf, inst.face);
    put_u16(buf, inst.bary_u);
    put_u16(buf, inst.bary_v);
    put_u16(buf, inst.guide0);
    put_u16(buf, inst.guide1);
    put_u16(buf, inst.clump);
    put_u16(buf, inst.length_q);
    put_u32(buf, inst.seed);
    buf.push(inst.weight0);
    buf.push(inst.layer);
    buf.push(inst.width_q);
    buf.push(inst.frizz_q);
    buf.push(inst.curl_q);
    buf.push(inst.azimuth_q);
    buf.push(inst.spread_q);
    buf.push(inst.freq_q);
    put_u32(buf, inst.pad);
}

fn put_vec3(buf: &mut Vec<u8>, v: Vec3) {
    put_f32(buf, v.x);
    put_f32(buf, v.y);
    put_f32(buf, v.z);
}

fn put_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_u32_at(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_f32_at(buf: &mut [u8], at: usize, v: f32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn get_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn get_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn get_f32(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn get_vec3(b: &[u8], o: usize) -> Vec3 {
    Vec3::new(get_f32(b, o), get_f32(b, o + 4), get_f32(b, o + 8))
}
