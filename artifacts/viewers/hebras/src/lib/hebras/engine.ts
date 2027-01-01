// Espejo del motor nativo (tools/hebras). Es una copia EXACTA del core:
// mismo RNG de 64 bits, mismo muestreo de caras, misma rejilla de guias y misma
// aritmetica de 32 bits. La puerta de paridad (scripts/parity.mjs) lo comprueba
// contra el dorado que genera el motor nativo; si esto se aleja, el pelo del
// visor y el del export ya no son el mismo pelo.

import { hashU, splitmix, u01 } from "./rng.ts";

export const CPS = 6;
export const INSTANCE_BYTES = 32;

const TAU = Math.fround(Math.PI * 2);
const F32_0999999 = Math.fround(0.999999);

export type Shape = {
  seed: number;
  guides: number;
  clumps: number;
  strands: number;
  length: number;
  gravity: number;
  fluff: number;
  clumpTight: number;
  spread: number;
  curl: number;
};

export type Deform = {
  bend: number;
  wind: number;
  windFreq: number;
  time: number;
  stiffness: number;
  groupLock: number;
};

export const defaultShape: Shape = {
  seed: 7,
  guides: 120,
  clumps: 16,
  strands: 9000,
  length: 0.66,
  gravity: 0.5,
  fluff: 0.78,
  clumpTight: 0.6,
  spread: 0.72,
  curl: 0.4,
};

export const defaultDeform: Deform = {
  bend: 0.16,
  wind: 0.28,
  windFreq: 0.32,
  time: 0,
  stiffness: 0.2,
  groupLock: 0.86,
};

export type Scalp = {
  pos: Float32Array;
  nrm: Float32Array;
  count: number;
  prob: Float32Array;
  alias: Uint32Array;
  total: number;
  radius: number;
  ellipsoid: [number, number, number];
};

export type Guide = {
  rest: Float32Array;
  anim: Float32Array;
  nx: number;
  ny: number;
  nz: number;
  tx: number;
  ty: number;
  tz: number;
  bx: number;
  by: number;
  bz: number;
  phase: number;
  clump: number;
  length: number;
};

export type Clump = { driver: number; phase: number; tightness: number; response: number };

export type Instances = {
  count: number;
  face: Uint32Array;
  g0: Uint16Array;
  g1: Uint16Array;
  w: Float32Array;
  layer: Uint8Array;
  length: Float32Array;
  frizz: Float32Array;
  curl: Float32Array;
  freq: Float32Array;
  azimuth: Float32Array;
  spread: Float32Array;
  width: Float32Array;
  seed: Uint32Array;
  clump: Uint16Array;
  bu: Float32Array;
  bv: Float32Array;
};

export type Groom = {
  scalp: Scalp;
  guides: Guide[];
  clumps: Clump[];
  instances: Instances;
  shape: Shape;
};

export type Cost = {
  bytesPerStrand: number;
  instanceBytes: number;
  naiveMeshBytes: number;
  guideBytes: number;
};

export function costOf(strands: number, guides: number): Cost {
  const bytesPerStrand = INSTANCE_BYTES;
  return {
    bytesPerStrand,
    instanceBytes: strands * bytesPerStrand,
    naiveMeshBytes: strands * (9 * 36 + 8 * 6 * 4),
    guideBytes: guides * 192,
  };
}

// --- aritmetica de 32 bits, como en el core --------------------------------

function f32(x: number): number {
  return Math.fround(x);
}

function lerp(a: number, b: number, t: number): number {
  const fa = f32(a);
  const fb = f32(b);
  return f32(fa + f32(f32(fb - fa) * f32(t)));
}

/** Longitud de un vec3: sqrt de la suma, como Vec3::length() del core. */
function len3(x: number, y: number, z: number): number {
  return f32(Math.sqrt(f32(f32(f32(f32(x * x) + f32(y * y)) + f32(z * z)))));
}

function clamp01(x: number): number {
  return x < 0 ? 0 : x > 1 ? 1 : x;
}

function q8(x: number): number {
  return Math.floor(f32(f32(f32(clamp01(x)) * 255) + 0.5));
}

function uq8(q: number): number {
  return f32(q * f32(1 / 255));
}

function q16(x: number): number {
  return Math.floor(f32(f32(f32(clamp01(x)) * 65535) + 0.5));
}

function uq16(q: number): number {
  return f32(q * f32(1 / 65535));
}

/** pack_len / unpack_len del core: el largo se guarda en 16 bits. */
function packLen(v: number): number {
  return q16(f32(f32(f32(v) - f32(0.25)) / f32(1.3)));
}

function unpackLen(q: number): number {
  return f32(f32(0.25) + f32(uq16(q) * f32(1.3)));
}

function unpackFreq(q: number): number {
  return lerp(1.6, 6.2, uq8(q));
}

/** Marco estable: tangente y binormal ortonormales, como basis() en math.rs. */
function basis(nx: number, ny: number, nz: number): number[] {
  const l = len3(nx, ny, nz);
  const k = l > 1e-8 ? f32(1 / l) : 0;
  const x = l > 1e-8 ? f32(nx * k) : 0;
  const y = l > 1e-8 ? f32(ny * k) : 1;
  const z = l > 1e-8 ? f32(nz * k) : 0;
  const hx = Math.abs(y) < 0.92 ? 0 : 1;
  const hy = Math.abs(y) < 0.92 ? 1 : 0;
  const tx = f32(f32(y * 0) - f32(z * hy));
  const ty = f32(f32(z * hx) - f32(x * 0));
  const tz = f32(f32(x * hy) - f32(y * hx));
  const tl = len3(tx, ty, tz);
  const tk = tl > 1e-8 ? f32(1 / tl) : 0;
  const tX = f32(tx * tk);
  const tY = f32(ty * tk);
  const tZ = f32(tz * tk);
  const bx = f32(f32(tY * z) - f32(tZ * y));
  const by = f32(f32(tZ * x) - f32(tX * z));
  const bz = f32(f32(tX * y) - f32(tY * x));
  const bl = len3(bx, by, bz);
  const bk = bl > 1e-8 ? f32(1 / bl) : 0;
  return [tX, tY, tZ, f32(bx * bk), f32(by * bk), f32(bz * bk)];
}

/** Catmull-Rom del core, con su formulacion exacta: (a + b + c + d) * 0.5. */
function catmull(pts: Float32Array, u: number, out: Float32Array): void {
  const n = CPS;
  const x = f32(clamp01(u) * (n - 1));
  const i = Math.min(n - 2, Math.floor(x));
  const t = f32(x - i);
  const at = (k: number, c: number) => pts[Math.max(0, Math.min(n - 1, k)) * 3 + c];
  const t2 = f32(t * t);
  const t3 = f32(t2 * t);
  for (let c = 0; c < 3; c++) {
    const p0 = at(i - 1, c);
    const p1 = at(i, c);
    const p2 = at(i + 1, c);
    const p3 = at(i + 2, c);
    const a = f32(p1 * 2);
    const b = f32(f32(p2 - p0) * t);
    const cc = f32((f32(f32(p0 * 2) - f32(p1 * 5)) + f32(p2 * 4) - p3) * t2);
    const d = f32(f32(f32(f32(p1 * 3) - p0) + p3) - f32(p2 * 3)) * t3;
    out[c] = f32((f32(f32(a + b) + cc) + d) * 0.5);
  }
}

// --- cuero: elipsoide con recorte de cara ----------------------------------

/**
 * Malla del cuero con el recorte de la cara, como ellipsoid_scalp() en el core.
 * Las areas se suman en 32 bits para que la tabla de alias sea identica.
 */
/** Muestreo de cara con la tabla de alias, igual que sample_face(). */
function sampleFace(scalp: Scalp, u: number, v: number): number {
  const n = scalp.count;
  if (n === 0) return 0;
  const uu = u < 0 ? 0 : u > F32_0999999 ? F32_0999999 : u;
  const i = Math.min(n - 1, Math.floor(f32(f32(uu) * n)));
  const y = v < 0 ? 0 : v > F32_0999999 ? F32_0999999 : v;
  return y < scalp.prob[i] ? i : scalp.alias[i];
}

/** Baricentricas: u01 del hash y del hash rotado 21, cuantizadas a 16 bits. */
function baryFromHash(hLo: number, hHi: number): [number, number] {
  let u = u01([hLo, hHi]);
  const rLo = ((hLo << 21) | (hHi >>> 11)) >>> 0;
  const rHi = ((hHi << 21) | (hLo >>> 11)) >>> 0;
  let v = u01([rLo, rHi]);
  if (u + v > 1) {
    u = 1 - u;
    v = 1 - v;
  }
  return [uq16(q16(u)), uq16(q16(v))];
}

function sampleTri(
  scalp: Scalp,
  face: number,
  bu: number,
  bv: number,
  outP: Float32Array,
  outN: Float32Array,
): void {
  let u = bu;
  let v = bv;
  let w = f32(f32(1 - u) - v);
  if (w < 0) {
    const s = f32(u + v);
    if (s > 1e-8) {
      u = f32(u / s);
      v = f32(v / s);
    }
    w = 0;
  }
  const o = face * 9;
  const p = scalp.pos;
  const n = scalp.nrm;
  outP[0] = f32(f32(f32(p[o] * w) + f32(p[o + 3] * u)) + f32(p[o + 6] * v));
  outP[1] = f32(f32(f32(p[o + 1] * w) + f32(p[o + 4] * u)) + f32(p[o + 7] * v));
  outP[2] = f32(f32(f32(p[o + 2] * w) + f32(p[o + 5] * u)) + f32(p[o + 8] * v));
  let gx = f32(f32(f32(n[o] * w) + f32(n[o + 3] * u)) + f32(n[o + 6] * v));
  let gy = f32(f32(f32(n[o + 1] * w) + f32(n[o + 4] * u)) + f32(n[o + 7] * v));
  let gz = f32(f32(f32(n[o + 2] * w) + f32(n[o + 5] * u)) + f32(n[o + 8] * v));
  const gl = len3(gx, gy, gz) || 1;
  outN[0] = f32(gx / gl);
  outN[1] = f32(gy / gl);
  outN[2] = f32(gz / gl);
}

// --- guias: colocacion y moldeado -----------------------------------------

function placeGuides(scalp: Scalp, shape: Shape, n: number): Guide[] {
  const roots: { p: number[]; nrm: number[]; salt: number }[] = [];
  const mean = f32(Math.sqrt(f32(scalp.total / n)));
  const minDist = f32(mean * 0.62);
  const minD2 = f32(minDist * minDist);
  const maxAttempts = n * 48;
  let attempts = 0;
  const p = new Float32Array(3);
  const nr = new Float32Array(3);
  while (roots.length < n && attempts < maxAttempts) {
    attempts++;
    const h = hashU(shape.seed, attempts, 11);
    const face = sampleFace(scalp, u01(h), u01(hashU(shape.seed, attempts, 12)));
    const hb = hashU(shape.seed, attempts, 13);
    const [bu, bv] = baryFromHash(hb[0], hb[1]);
    sampleTri(scalp, face, bu, bv, p, nr);
    let ok = true;
    for (const r of roots) {
      const dx = f32(r.p[0] - p[0]);
      const dy = f32(r.p[1] - p[1]);
      const dz = f32(r.p[2] - p[2]);
      if (f32(f32(f32(dx * dx) + f32(dy * dy)) + f32(dz * dz)) < minD2) {
        ok = false;
        break;
      }
    }
    if (ok || attempts > n * 24) {
      roots.push({ p: [p[0], p[1], p[2]], nrm: [nr[0], nr[1], nr[2]], salt: attempts });
    }
  }
  while (roots.length < n) {
    const i = roots.length;
    const h = hashU(shape.seed, i, 14);
    const face = sampleFace(scalp, u01(h), u01(hashU(shape.seed, i, 15)));
    const hb = hashU(shape.seed, i, 16);
    const [bu, bv] = baryFromHash(hb[0], hb[1]);
    sampleTri(scalp, face, bu, bv, p, nr);
    roots.push({ p: [p[0], p[1], p[2]], nrm: [nr[0], nr[1], nr[2]], salt: i });
  }
  return roots.map((r, i) => shapeGuide(r, shape, scalp.radius, (r.salt + i) >>> 0));
}

function shapeGuide(
  r: { p: number[]; nrm: number[] },
  shape: Shape,
  radius: number,
  salt: number,
): Guide {
  const nrm = r.nrm;
  const [tx, ty, tz, bx, by, bz] = basis(nrm[0], nrm[1], nrm[2]);
  const h1 = u01(hashU(shape.seed, salt, 21));
  const crown = clamp01(f32(r.p[1] / f32(radius * 1.15)));
  const length = f32(
    f32(f32(f32(shape.length * radius) * lerp(0.72, 1.18, crown)) * lerp(0.88, 1.12, h1)),
  );
  const hr = f32(Math.sqrt(f32(f32(r.p[0] * r.p[0]) + f32(r.p[2] * r.p[2]))));
  let wx = 0;
  let wz = 0;
  if (hr > f32(radius * 0.08)) {
    const wl = len3(f32(-r.p[2]), 0, r.p[0]);
    const wk = wl > 1e-8 ? f32(1 / wl) : 0;
    const ws = f32(f32(Math.min(1, f32(hr / radius))) * f32(0.22));
    wx = f32(f32(f32(f32(-r.p[2]) * wk)) * ws);
    wz = f32(f32(f32(f32(r.p[0]) * wk)) * ws);
  }
  const s22 = f32(f32(u01(hashU(shape.seed, salt, 22)) * 2) - 1);
  const s23 = f32(f32(u01(hashU(shape.seed, salt, 23)) * 2) - 1);
  const leanTX = f32(f32(tx * s22) * f32(0.22));
  const leanTY = f32(f32(ty * s22) * f32(0.22));
  const leanTZ = f32(f32(tz * s22) * f32(0.22));
  const leanBX = f32(f32(bx * s23) * f32(0.22));
  const leanBY = f32(f32(by * s23) * f32(0.22));
  const leanBZ = f32(f32(bz * s23) * f32(0.22));
  let dx = f32(f32(f32(nrm[0] + f32(leanTX + leanBX)) + wx) + 0);
  let dy = f32(f32(f32(nrm[1] + f32(leanTY + leanBY)) + 0) + 0.04);
  let dz = f32(f32(f32(nrm[2] + f32(leanTZ + leanBZ)) + wz) + f32(-0.12));
  const dl = len3(dx, dy, dz);
  const dk = dl > 1e-8 ? f32(1 / dl) : 0;
  dx = f32(dx * dk);
  dy = f32(dy * dk);
  dz = f32(dz * dk);
  const rest = new Float32Array(CPS * 3);
  const seg = f32(length / (CPS - 1));
  let px = f32(r.p[0] + f32(nrm[0] * f32(radius * 0.004)));
  let py = f32(r.p[1] + f32(nrm[1] * f32(radius * 0.004)));
  let pz = f32(r.p[2] + f32(nrm[2] * f32(radius * 0.004)));
  rest[0] = px;
  rest[1] = py;
  rest[2] = pz;
  const grav = Math.min(1.4, Math.max(0, shape.gravity));
  for (let i = 1; i < CPS; i++) {
    const u = f32(i / (CPS - 1));
    const droop = f32(f32(grav * u) * u);
    // La gravedad tira solo hacia abajo: (0, -1, 0) * droop.
    const fx = f32(nrm[0] * f32(0.05));
    const fy = f32(-0.15);
    const fz = f32(-0.28);
    const w = f32(f32(0.18) * u);
    dx = f32(f32(f32(dx * f32(1 - droop)) + f32(0 * droop)) + f32(fx * w));
    dy = f32(f32(f32(dy * f32(1 - droop)) + f32(f32(-1) * droop)) + f32(fy * w));
    dz = f32(f32(f32(dz * f32(1 - droop)) + f32(0 * droop)) + f32(fz * w));
    const dl2 = len3(dx, dy, dz);
    const dk2 = dl2 > 1e-8 ? f32(1 / dl2) : 0;
    dx = f32(dx * dk2);
    dy = f32(dy * dk2);
    dz = f32(dz * dk2);
    px = f32(px + f32(dx * seg));
    py = f32(py + f32(dy * seg));
    pz = f32(pz + f32(dz * seg));
    rest[i * 3] = px;
    rest[i * 3 + 1] = py;
    rest[i * 3 + 2] = pz;
  }
  return {
    rest,
    anim: rest.slice(),
    nx: nrm[0],
    ny: nrm[1],
    nz: nrm[2],
    tx,
    ty,
    tz,
    bx,
    by,
    bz,
    phase: u01(hashU(shape.seed, salt, 24)),
    clump: 0,
    length,
  };
}

function cluster(guides: Guide[], k: number, shape: Shape): Clump[] {
  const n = guides.length;
  const kk = Math.max(1, Math.min(k, n));
  const seeds = [0];
  while (seeds.length < kk) {
    let best = 0;
    let bestD = -1;
    for (let i = 0; i < n; i++) {
      let dmin = Infinity;
      const px = guides[i].rest[0];
      const py = guides[i].rest[1];
      const pz = guides[i].rest[2];
      for (const s of seeds) {
        const dx = f32(guides[s].rest[0] - px);
        const dy = f32(guides[s].rest[1] - py);
        const dz = f32(guides[s].rest[2] - pz);
        const d = f32(f32(f32(dx * dx) + f32(dy * dy)) + f32(dz * dz));
        if (d < dmin) dmin = d;
      }
      if (dmin > bestD) {
        bestD = dmin;
        best = i;
      }
    }
    seeds.push(best);
  }
  for (let i = 0; i < n; i++) {
    const px = guides[i].rest[0];
    const py = guides[i].rest[1];
    const pz = guides[i].rest[2];
    let best = 0;
    let bestD = Infinity;
    for (let s = 0; s < seeds.length; s++) {
      const g = guides[seeds[s]];
      const dx = f32(g.rest[0] - px);
      const dy = f32(g.rest[1] - py);
      const dz = f32(g.rest[2] - pz);
      const d = f32(f32(f32(dx * dx) + f32(dy * dy)) + f32(dz * dz));
      if (d < bestD) {
        bestD = d;
        best = s;
      }
    }
    guides[i].clump = best;
  }
  const clumps: Clump[] = seeds.map((seedIndex, s) => ({
    driver: seedIndex,
    phase: u01(hashU(shape.seed, s, 31)),
    tightness: Math.min(1, f32(shape.clumpTight * lerp(0.82, 1.0, u01(hashU(shape.seed, s, 32))))),
    response: lerp(0.86, 1.0, u01(hashU(shape.seed, s, 33))),
  }));
  for (let s = 0; s < clumps.length; s++) {
    let ax = 0;
    let ay = 0;
    let az = 0;
    let count = 0;
    for (let i = 0; i < n; i++) {
      if (guides[i].clump !== s) continue;
      ax = f32(ax + guides[i].rest[0]);
      ay = f32(ay + guides[i].rest[1]);
      az = f32(az + guides[i].rest[2]);
      count++;
    }
    if (!count) continue;
    ax = f32(ax / count);
    ay = f32(ay / count);
    az = f32(az / count);
    let driver = seeds[s];
    let bestD = Infinity;
    for (let i = 0; i < n; i++) {
      if (guides[i].clump !== s) continue;
      const dx = f32(guides[i].rest[0] - ax);
      const dy = f32(guides[i].rest[1] - ay);
      const dz = f32(guides[i].rest[2] - az);
      const d = f32(f32(f32(dx * dx) + f32(dy * dy)) + f32(dz * dz));
      if (d < bestD) {
        bestD = d;
        driver = i;
      }
    }
    clumps[s].driver = driver;
  }
  return clumps;
}

// --- rejilla de guias: atado en O(1) esperado --------------------------------

type Grid = {
  origin: [number, number, number];
  cell: number;
  dim: [number, number, number];
  head: Int32Array;
  next: Int32Array;
  items: Uint16Array;
};

function buildGrid(guides: Guide[]): Grid {
  let lo: [number, number, number] = [guides[0].rest[0], guides[0].rest[1], guides[0].rest[2]];
  let hi: [number, number, number] = [lo[0], lo[1], lo[2]];
  for (const g of guides) {
    lo = [Math.min(lo[0], g.rest[0]), Math.min(lo[1], g.rest[1]), Math.min(lo[2], g.rest[2])];
    hi = [Math.max(hi[0], g.rest[0]), Math.max(hi[1], g.rest[1]), Math.max(hi[2], g.rest[2])];
  }
  const ext = [f32(hi[0] - lo[0]), f32(hi[1] - lo[1]), f32(hi[2] - lo[2])];
  const span = Math.max(Math.max(ext[0], ext[1]), ext[2], 1e-3);
  const cell = Math.max(f32(span / Math.cbrt(guides.length)), f32(span / 16));
  const dim: [number, number, number] = [
    Math.min(64, Math.max(1, Math.ceil(f32(ext[0] / cell)) + 3)),
    Math.min(64, Math.max(1, Math.ceil(f32(ext[1] / cell)) + 3)),
    Math.min(64, Math.max(1, Math.ceil(f32(ext[2] / cell)) + 3)),
  ];
  const cells = dim[0] * dim[1] * dim[2];
  const head = new Int32Array(cells).fill(-1);
  const next = new Int32Array(guides.length).fill(-1);
  const items = new Uint16Array(guides.length);
  const origin: [number, number, number] = [f32(lo[0] - cell), f32(lo[1] - cell), f32(lo[2] - cell)];
  for (let i = 0; i < guides.length; i++) {
    const c = cellIndex(origin, cell, dim, guides[i].rest[0], guides[i].rest[1], guides[i].rest[2]);
    items[i] = i;
    next[i] = head[c];
    head[c] = i;
  }
  return { origin, cell, dim, head, next, items };
}

function cellIndex(
  origin: [number, number, number],
  cell: number,
  dim: [number, number, number],
  x: number,
  y: number,
  z: number,
): number {
  const ix = Math.min(dim[0] - 1, Math.max(0, Math.floor(f32(f32(x - origin[0]) / cell))));
  const iy = Math.min(dim[1] - 1, Math.max(0, Math.floor(f32(f32(y - origin[1]) / cell))));
  const iz = Math.min(dim[2] - 1, Math.max(0, Math.floor(f32(f32(z - origin[2]) / cell))));
  return (iz * dim[1] + iy) * dim[0] + ix;
}

/** Las dos guias mas cercanas, como nearest_two() del core. */
function nearestTwo(
  px: number,
  py: number,
  pz: number,
  guides: Guide[],
  grid: Grid,
): [number, number, number] {
  let bestI = 0;
  let bestD = Infinity;
  let secondI = 0;
  let secondD = Infinity;
  let found = 0;
  const baseIx = Math.floor(f32(f32(px - grid.origin[0]) / grid.cell));
  const baseIy = Math.floor(f32(f32(py - grid.origin[1]) / grid.cell));
  const baseIz = Math.floor(f32(f32(pz - grid.origin[2]) / grid.cell));
  const dist2 = (gx: number) => {
    const dx = f32(guides[gx].rest[0] - px);
    const dy = f32(guides[gx].rest[1] - py);
    const dz = f32(guides[gx].rest[2] - pz);
    return f32(f32(f32(dx * dx) + f32(dy * dy)) + f32(dz * dz));
  };
  for (let radius = 1; radius <= 6 && found < 2; radius++) {
    const r = radius;
    for (let dz = -r; dz <= r; dz++) {
      for (let dy = -r; dy <= r; dy++) {
        for (let dx = -r; dx <= r; dx++) {
          if (radius > 1 && Math.abs(dx) < r && Math.abs(dy) < r && Math.abs(dz) < r) continue;
          const ix = baseIx + dx;
          const iy = baseIy + dy;
          const iz = baseIz + dz;
          if (ix < 0 || iy < 0 || iz < 0 || ix >= grid.dim[0] || iy >= grid.dim[1] || iz >= grid.dim[2]) {
            continue;
          }
          const cell = (iz * grid.dim[1] + iy) * grid.dim[0] + ix;
          let node = grid.head[cell];
          while (node >= 0) {
            const idx = grid.items[node];
            const d = dist2(idx);
            found++;
            if (d < bestD) {
              secondD = bestD;
              secondI = bestI;
              bestD = d;
              bestI = idx;
            } else if (d < secondD && idx !== bestI) {
              secondD = d;
              secondI = idx;
            }
            node = grid.next[node];
          }
        }
      }
    }
  }
  if (found === 0) {
    for (let idx = 0; idx < guides.length; idx++) {
      const d = dist2(idx);
      if (d < bestD) {
        secondD = bestD;
        secondI = bestI;
        bestD = d;
        bestI = idx;
      } else if (d < secondD) {
        secondD = d;
        secondI = idx;
      }
    }
    if (guides.length <= 1) return [0, 0, 1];
    const inv0 = f32(1 / f32(f32(Math.sqrt(bestD)) + 1e-4));
    const inv1 = f32(1 / f32(f32(Math.sqrt(secondD)) + 1e-4));
    return [bestI, secondI, Math.min(1, Math.max(0.5, f32(inv0 / f32(inv0 + inv1))))];
  }
  if (secondD === Infinity) return [bestI, bestI, 1];
  const inv0 = f32(1 / f32(f32(Math.sqrt(bestD)) + 1e-4));
  const inv1 = f32(1 / f32(f32(Math.sqrt(secondD)) + 1e-4));
  const w = f32(inv0 / f32(inv0 + inv1));
  return [bestI, secondI, Math.min(1, Math.max(0.5, w))];
}

// --- generacion -------------------------------------------------------------

export function generate(input: Shape, scalp: Scalp): Groom {
  const shape: Shape = {
    seed: input.seed,
    guides: input.guides,
    clumps: input.clumps,
    strands: input.strands,
    length: f32(input.length),
    gravity: f32(input.gravity),
    fluff: f32(input.fluff),
    clumpTight: f32(input.clumpTight),
    spread: f32(input.spread),
    curl: f32(input.curl),
  };
  const guidesN = Math.max(8, Math.min(480, Math.round(shape.guides)));
  const clumpsN = Math.max(1, Math.min(guidesN, Math.round(shape.clumps)));
  const strands = Math.max(1, Math.round(shape.strands));
  const guides = placeGuides(scalp, shape, guidesN);
  const clumps = cluster(guides, clumpsN, shape);
  const instances = fillInstances(scalp, guides, shape, strands);
  return { scalp, guides, clumps, instances, shape: { ...shape, guides: guidesN, clumps: clumpsN, strands } };
}

function fillInstances(scalp: Scalp, guides: Guide[], shape: Shape, strands: number): Instances {
  const inst: Instances = {
    count: strands,
    face: new Uint32Array(strands),
    g0: new Uint16Array(strands),
    g1: new Uint16Array(strands),
    w: new Float32Array(strands),
    layer: new Uint8Array(strands),
    length: new Float32Array(strands),
    frizz: new Float32Array(strands),
    curl: new Float32Array(strands),
    freq: new Float32Array(strands),
    azimuth: new Float32Array(strands),
    spread: new Float32Array(strands),
    width: new Float32Array(strands),
    seed: new Uint32Array(strands),
    clump: new Uint16Array(strands),
    bu: new Float32Array(strands),
    bv: new Float32Array(strands),
  };
  const grid = buildGrid(guides);
  const p = new Float32Array(3);
  const nr = new Float32Array(3);
  const gcount = guides.length;
  for (let i = 0; i < strands; i++) {
    const h0 = hashU(shape.seed, i, 1);
    const h1 = hashU(shape.seed, i, 2);
    const h2 = hashU(shape.seed, i, 3);
    const face = sampleFace(scalp, u01(h0), u01(h1));
    const [bu, bv] = baryFromHash(h2[0], h2[1]);
    sampleTri(scalp, face, bu, bv, p, nr);
    const [g0, g1, w0] = nearestTwo(p[0], p[1], p[2], guides, grid);
    const primary = Math.min(g0, gcount - 1);
    const layerR = u01(hashU(shape.seed, i, 4));
    const layer = layerR < 0.68 ? 0 : layerR < 0.9 ? 1 : 2;
    const spec =
      layer === 2
        ? [1.02, 1.38, 0.55, 1.0, 0.15, 0.55, 1.0, 0.72]
        : layer === 1
          ? [0.78, 1.08, 0.22, 0.55, 0.25, 0.85, 0.72, 1.0]
          : [0.4, 0.74, 0.06, 0.28, 0.08, 0.4, 0.38, 0.78];
    inst.face[i] = face;
    inst.bu[i] = bu;
    inst.bv[i] = bv;
    inst.g0[i] = primary;
    inst.g1[i] = Math.min(g1, gcount - 1);
    // El peso se guarda cuantizado a 8 bits, como weight0 del registro de
    // 32 bytes del core: si queda el float crudo, el pelo del visor y el del
    // export mezclan las guias con pesos distintos.
    inst.w[i] = uq8(q8(w0));
    inst.layer[i] = layer;
    inst.clump[i] = guides[primary].clump;
    inst.length[i] = unpackLen(packLen(lerp(spec[0], spec[1], u01(hashU(shape.seed, i, 5)))));
    inst.frizz[i] = uq8(
      q8(
        f32(
          lerp(spec[2], spec[3], u01(hashU(shape.seed, i, 6))) *
            f32(Math.min(1.5, Math.max(0, shape.fluff))),
        ),
      ),
    );
    inst.curl[i] = uq8(
      q8(
        f32(
          lerp(spec[4], spec[5], u01(hashU(shape.seed, i, 7))) *
            f32(Math.min(1.5, Math.max(0, shape.curl))),
        ),
      ),
    );
    inst.freq[i] = unpackFreq(q8((f32(lerp(1.6, 6.2, u01(hashU(shape.seed, i, 8))) - 1.6) / 4.6)));
    inst.azimuth[i] = f32(uq8(q8(u01(hashU(shape.seed, i, 10)))) * TAU);
    inst.spread[i] = uq8(q8(spec[6]));
    inst.width[i] = uq8(q8(spec[7]));
    inst.seed[i] = hashU(shape.seed, i, 9)[0];
  }
  return inst;
}

/** deform_guides() del core: O(G·C), sin estado. */
export function deformGuides(groom: Groom, d: Deform) {
  const wl = f32(Math.hypot(1, 0, 0.12)) || 1;
  const wx = f32(1 / wl);
  const wy = 0;
  const wz = f32(0.12 / wl);
  const stiff = Math.min(1, Math.max(0, d.stiffness));
  const lock = Math.min(1, Math.max(0, d.groupLock));
  for (const g of groom.guides) {
    const clump = groom.clumps[g.clump] ?? groom.clumps[0];
    const phase = lerp(g.phase, clump.phase, lock);
    const t = f32(d.time * d.windFreq);
    const signal = f32(
      f32(d.wind) *
        f32(
          f32(
            f32(Math.sin(f32(f32(t * TAU) + f32(phase * TAU))) * 0.75) +
              f32(Math.sin(f32(f32(t * 2.13) * TAU) + f32(phase * 3.1)) * 0.25),
          ),
        ),
    );
    const amount = f32(f32(f32(d.bend + signal) * f32(1 - stiff)) * clump.response);
    g.anim[0] = g.rest[0];
    g.anim[1] = g.rest[1];
    g.anim[2] = g.rest[2];
    for (let i = 1; i < CPS; i++) {
      const u = f32(i / (CPS - 1));
      const env = f32(u * u);
      const rx = f32(g.rest[i * 3] - g.rest[(i - 1) * 3]);
      const ry = f32(g.rest[i * 3 + 1] - g.rest[(i - 1) * 3 + 1]);
      const rz = f32(g.rest[i * 3 + 2] - g.rest[(i - 1) * 3 + 2]);
      const segLen = Math.max(1e-6, len3(rx, ry, rz));
      const dx = f32(rx / segLen);
      const dy = f32(ry / segLen);
      const dz = f32(rz / segLen);
      const bx = f32(dx + f32(wx * amount));
      const by = f32(dy + f32(wy * amount));
      const bz = f32(dz + f32(wz * amount));
      const bl = f32(Math.hypot(bx, by, bz)) || 1;
      const lx = f32(dx + f32(f32(f32(bx / bl) - dx) * env));
      const ly = f32(dy + f32(f32(f32(by / bl) - dy) * env));
      const lz = f32(dz + f32(f32(f32(bz / bl) - dz) * env));
      const ll = f32(Math.hypot(lx, ly, lz)) || 1;
      g.anim[i * 3] = f32(g.anim[(i - 1) * 3] + f32(f32(lx / ll) * segLen));
      g.anim[i * 3 + 1] = f32(g.anim[(i - 1) * 3 + 1] + f32(f32(ly / ll) * segLen));
      g.anim[i * 3 + 2] = f32(g.anim[(i - 1) * 3 + 2] + f32(f32(lz / ll) * segLen));
    }
  }
}

// --- evaluacion de hebra -----------------------------------------------------

const sample3 = new Float32Array(3);

/** Empuja un punto fuera del elipsoide, como push_ellipsoid(). */
function pushEllipsoid(
  x: number,
  y: number,
  z: number,
  r: [number, number, number],
  margin: number,
): [number, number, number] {
  const qx = f32(x / Math.max(1e-4, r[0]));
  const qy = f32(y / Math.max(1e-4, r[1]));
  const qz = f32(z / Math.max(1e-4, r[2]));
  const m = len3(qx, qy, qz);
  const limit = f32(1 + margin);
  if (m < limit && m > 1e-6) {
    const s = f32(limit / m);
    return [f32(x * s), f32(y * s), f32(z * s)];
  }
  return [x, y, z];
}

/** eval_strand() del core. Escribe los puntos en out (3 por segmento). */
export function evalStrand(groom: Groom, index: number, segments: number, out: Float32Array): void {
  const seg = Math.min(Math.max(2, segments), 16);
  const inst = groom.instances;
  const p = new Float32Array(3);
  const nr = new Float32Array(3);
  sampleTri(groom.scalp, inst.face[index], inst.bu[index], inst.bv[index], p, nr);
  const [tx, ty, tz, bx, by, bz] = basis(nr[0], nr[1], nr[2]);
  const g0 = groom.guides[inst.g0[index]];
  const g1 = groom.guides[inst.g1[index]];
  const clump = groom.clumps[inst.clump[index]];
  const driver = groom.guides[clump.driver];
  const w = inst.w[index];
  const lengthScale = inst.length[index];
  const meanLen = Math.max(1e-4, f32(groom.shape.length * groom.scalp.radius));
  const fluff = Math.min(1.5, Math.max(0, groom.shape.fluff));
  const layerTight = inst.layer[index] === 2 ? 0.12 : inst.layer[index] === 1 ? 0.62 : 1;
  const az = inst.azimuth[index];
  const frizz = inst.frizz[index];
  const curl = inst.curl[index];
  const freq = inst.freq[index];
  const spread = f32(groom.shape.spread * inst.spread[index]);
  const rootX = p[0];
  const rootY = p[1];
  const rootZ = p[2];
  for (let s = 0; s < seg; s++) {
    const u = f32(s / (seg - 1));
    const l0 = guideLocal(g0, u);
    const l1 = guideLocal(g1, u);
    let lx = f32(f32(f32(l0[0] * w) + f32(l1[0] * f32(1 - w))) * lengthScale);
    let ly = f32(f32(f32(l0[1] * w) + f32(l1[1] * f32(1 - w))) * lengthScale);
    let lz = f32(f32(f32(l0[2] * w) + f32(l1[2] * f32(1 - w))) * lengthScale);
    const ld = guideLocal(driver, u);
    const tight = Math.min(
      0.94,
      Math.max(0, f32(f32(f32(clump.tightness * layerTight) * f32(1 - f32(fluff * f32(u * u)))))),
    );
    lx = lerp(lx, f32(ld[0] * lengthScale), tight);
    ly = lerp(ly, f32(ld[1] * lengthScale), tight);
    lz = lerp(lz, f32(ld[2] * lengthScale), tight);
    const splay = f32(f32(f32(spread * meanLen) * 0.22) * u);
    lx = f32(lx + f32(Math.cos(az) * splay));
    lz = f32(lz + f32(Math.sin(az) * splay));
    const h1 = splitmix((inst.seed[index] >>> 0) ^ ((s << 17) >>> 0) ^ 0x51, 0);
    const h2 = splitmix(h1[0] ^ 0x9e37, h1[1]);
    const amp = f32(f32(f32(frizz * meanLen) * f32(u * u)) * 0.28);
    lx = f32(lx + f32((u01(h1) * 2 - 1) * amp));
    lz = f32(lz + f32((u01(h2) * 2 - 1) * amp));
    // root + tangente*x + normal*y + binormal*z, como en el core.
    let x = f32(f32(f32(rootX + f32(tx * lx)) + f32(nr[0] * ly)) + f32(bx * lz));
    let y = f32(f32(f32(rootY + f32(ty * lx)) + f32(nr[1] * ly)) + f32(by * lz));
    let z = f32(f32(f32(rootZ + f32(tz * lx)) + f32(nr[2] * ly)) + f32(bz * lz));
    if (u > 0.02 && u < 0.42) {
      const rise = f32(
        f32(f32(f32(x - rootX) * nr[0]) + f32(f32(y - rootY) * nr[1])) + f32(f32(z - rootZ) * nr[2]),
      );
      const minR = f32(f32(meanLen * 0.02) * u);
      if (rise < minR) {
        x = f32(x + f32(nr[0] * f32(minR - rise)));
        y = f32(y + f32(nr[1] * f32(minR - rise)));
        z = f32(z + f32(nr[2] * f32(minR - rise)));
      }
    }
    if (u > 0.03) {
      const pushed = pushEllipsoid(x, y, z, groom.scalp.ellipsoid, 0.015);
      x = pushed[0];
      y = pushed[1];
      z = pushed[2];
    }
    out[s * 3] = x;
    out[s * 3 + 1] = y;
    out[s * 3 + 2] = z;
  }
  applyCurl(out, seg, az, freq, curl, meanLen, nr);
}

function guideLocal(g: Guide, u: number): [number, number, number] {
  catmull(g.anim, u, sample3);
  const dx = f32(sample3[0] - g.anim[0]);
  const dy = f32(sample3[1] - g.anim[1]);
  const dz = f32(sample3[2] - g.anim[2]);
  return [
    f32(f32(dx * g.tx) + f32(dy * g.ty) + f32(dz * g.tz)),
    f32(f32(dx * g.nx) + f32(dy * g.ny) + f32(dz * g.nz)),
    f32(f32(dx * g.bx) + f32(dy * g.by) + f32(dz * g.bz)),
  ];
}

const curlShift = new Float32Array(48);

function applyCurl(
  pts: Float32Array,
  n: number,
  az: number,
  freq: number,
  curl: number,
  meanLen: number,
  normal: Float32Array,
): void {
  if (curl < 0.02 || n < 3) return;
  const base = basis(normal[0], normal[1], normal[2]);
  let sx = base[0];
  let sy = base[1];
  let sz = base[2];
  for (let i = 0; i < n; i++) {
    const pi = Math.max(0, i - 1) * 3;
    const ni = Math.min(n - 1, i + 1) * 3;
    let tx = f32(pts[ni] - pts[pi]);
    let ty = f32(pts[ni + 1] - pts[pi + 1]);
    let tz = f32(pts[ni + 2] - pts[pi + 2]);
    // Tangente, lateral y binormal con los mismos respaldos que el core:
    // cuando degeneran, el core usa un marco nuevo y aqui tambien.
    const tl = len3(tx, ty, tz);
    if (tl > 1e-8) {
      const tk = f32(1 / tl);
      tx = f32(tx * tk);
      ty = f32(ty * tk);
      tz = f32(tz * tk);
    } else {
      tx = normal[0];
      ty = normal[1];
      tz = normal[2];
    }
    const dot = f32(f32(f32(sx * tx) + f32(sy * ty)) + f32(sz * tz));
    sx = f32(sx - f32(tx * dot));
    sy = f32(sy - f32(ty * dot));
    sz = f32(sz - f32(tz * dot));
    const sl = len3(sx, sy, sz);
    if (sl > 1e-8) {
      const sk = f32(1 / sl);
      sx = f32(sx * sk);
      sy = f32(sy * sk);
      sz = f32(sz * sk);
    } else {
      const fb = basis(tx, ty, tz);
      sx = fb[0];
      sy = fb[1];
      sz = fb[2];
    }
    let bnx = f32(f32(ty * sz) - f32(tz * sy));
    let bny = f32(f32(tz * sx) - f32(tx * sz));
    let bnz = f32(f32(tx * sy) - f32(ty * sx));
    const bl = len3(bnx, bny, bnz);
    if (bl > 1e-8) {
      const bk = f32(1 / bl);
      bnx = f32(bnx * bk);
      bny = f32(bny * bk);
      bnz = f32(bnz * bk);
    } else {
      const fb = basis(tx, ty, tz);
      bnx = fb[3];
      bny = fb[4];
      bnz = fb[5];
    }
    const u = f32(i / (n - 1));
    const ang = f32(az + f32(u * f32(freq * TAU)));
    const rad = f32(f32(f32(f32(curl * meanLen) * 0.06) * Math.sin(f32(u * Math.PI))));
    const c = f32(Math.cos(ang) * rad);
    const sn = f32(Math.sin(ang) * rad);
    curlShift[i * 3] = f32(pts[i * 3] + f32(f32(sx * c) + f32(bnx * sn)));
    curlShift[i * 3 + 1] = f32(pts[i * 3 + 1] + f32(f32(sy * c) + f32(bny * sn)));
    curlShift[i * 3 + 2] = f32(pts[i * 3 + 2] + f32(f32(sz * c) + f32(bnz * sn)));
  }
  for (let k = 0; k < n * 3; k++) pts[k] = curlShift[k];
}

/** Color de hebra: la misma formula que strand_rgba() del core. */
export function strandColor(seed: number, u: number): [number, number, number] {
  const m = u01(splitmix(seed >>> 0, 0));
  const root: [number, number, number] = [
    f32(0.52 + f32(f32(0.06 - 0.52) * m)),
    f32(0.31 + f32(f32(0.035 - 0.31) * m)),
    f32(0.16 + f32(f32(0.022 - 0.16) * m)),
  ];
  const tipBase: [number, number, number] = [0.78, 0.56, 0.32];
  const tipT = f32(0.26 + f32(0.28 * f32(1 - m)));
  const ao = lerp(0.58, 1.0, Math.pow(clamp01(u), 0.48));
  const out: [number, number, number] = [0, 0, 0];
  const t = f32(Math.pow(clamp01(u), 0.8));
  for (let c = 0; c < 3; c++) {
    // raiz -> punta: la punta es la raiz mezclada con el tinte claro.
    const tip = lerp(root[c], tipBase[c], tipT);
    out[c] = f32(f32(lerp(root[c], tip, t)) * ao);
  }
  const jit = f32((u01(splitmix((seed >>> 0) ^ 0xa5a5, 0)) * 2 - 1) * 0.035);
  out[0] = Math.min(1, Math.max(0, f32(out[0] + jit)));
  out[1] = Math.min(1, Math.max(0, f32(out[1] + f32(jit * 0.45))));
  out[2] = Math.min(1, Math.max(0, f32(out[2] - f32(jit * 0.2))));
  return out;
}

// --- buffers de cintas para el visor -----------------------------------------

export type RibbonBuffers = {
  positions: Float32Array;
  normals: Float32Array;
  colors: Float32Array;
  tangents: Float32Array;
  uvs: Float32Array;
  /** Raiz de la hebra, repetida en cada vertice. El viento dobla respecto a ella. */
  roots: Float32Array;
  /** u^2 a lo largo de la fibra. La raiz no se mueve. */
  env: Float32Array;
  phaseGuide: Float32Array;
  phaseClump: Float32Array;
  indices: Uint32Array;
  strands: number;
  segments: number;
};

export function emptyRibbons(maxStrands: number, segments: number): RibbonBuffers {
  const seg = Math.max(2, Math.min(16, segments));
  const verts = maxStrands * seg * 2;
  return {
    positions: new Float32Array(verts * 3),
    normals: new Float32Array(verts * 3),
    colors: new Float32Array(verts * 3),
    tangents: new Float32Array(verts * 4),
    uvs: new Float32Array(verts * 2),
    roots: new Float32Array(verts * 3),
    env: new Float32Array(verts),
    phaseGuide: new Float32Array(verts),
    phaseClump: new Float32Array(verts),
    indices: new Uint32Array(maxStrands * (seg - 1) * 6),
    strands: 0,
    segments: seg,
  };
}

export function writeRibbons(
  groom: Groom,
  buffers: RibbonBuffers,
  mask: { under: boolean; awn: boolean; fly: boolean },
): number {
  const seg = buffers.segments;
  const inst = groom.instances;
  const allow = [mask.under, mask.awn, mask.fly];
  let written = 0;
  const max = Math.floor(buffers.positions.length / (seg * 2 * 3));
  const pts = new Float32Array(seg * 3);
  const nr = new Float32Array(3);
  const p = new Float32Array(3);
  for (let i = 0; i < inst.count && written < max; i++) {
    if (!allow[inst.layer[i]]) continue;
    evalStrand(groom, i, seg, pts);
    const base = written * seg * 2;
    sampleTri(groom.scalp, inst.face[i], inst.bu[i], inst.bv[i], p, nr);
    const bx = nr[1];
    const by = -nr[2];
    const bz = nr[0];
    const widthMul = f32(0.45 + inst.width[i]);
    const rootX = pts[0];
    const rootY = pts[1];
    const rootZ = pts[2];
    const phaseG = groom.guides[inst.g0[i]]?.phase ?? 0;
    const phaseC = groom.clumps[inst.clump[i]]?.phase ?? phaseG;
    for (let s = 0; s < seg; s++) {
      const u = f32(s / (seg - 1));
      const i0 = Math.max(0, s - 1);
      const i1 = Math.min(seg - 1, s + 1);
      let dx = f32(pts[i1 * 3] - pts[i0 * 3]);
      let dy = f32(pts[i1 * 3 + 1] - pts[i0 * 3 + 1]);
      let dz = f32(pts[i1 * 3 + 2] - pts[i0 * 3 + 2]);
      const tl = f32(Math.hypot(dx, dy, dz)) || 1;
      dx = f32(dx / tl);
      dy = f32(dy / tl);
      dz = f32(dz / tl);
      const dot = f32(f32(f32(bx * dx) + f32(by * dy)) + f32(bz * dz));
      let sx = f32(bx - f32(dx * dot));
      let sy = f32(by - f32(dy * dot));
      let sz = f32(bz - f32(dz * dot));
      const sl = f32(Math.hypot(sx, sy, sz)) || 1;
      sx = f32(sx / sl);
      sy = f32(sy / sl);
      sz = f32(sz / sl);
      const half = f32(f32(f32(groom.scalp.radius * 0.00145) * widthMul) * lerp(1.0, 0.2, u));
      let nx = f32(f32(dy * sz) - f32(dz * sy));
      let ny = f32(f32(dz * sx) - f32(dx * sz));
      let nz = f32(f32(dx * sy) - f32(dy * sx));
      const nl = len3(nx, ny, nz);
      const nk = nl > 1e-8 ? f32(1 / nl) : 0;
      nx = f32(nx * nk);
      ny = f32(ny * nk);
      nz = f32(nz * nk);
      const col = strandColor(inst.seed[i], u);
      const env = f32(u * u);
      for (let side = 0; side < 2; side++) {
        const sign = side === 0 ? -1 : 1;
        const slot = base + s * 2 + side;
        const vi = slot * 3;
        buffers.positions[vi] = pts[s * 3];
        buffers.positions[vi + 1] = pts[s * 3 + 1];
        buffers.positions[vi + 2] = pts[s * 3 + 2];
        buffers.normals[vi] = nx;
        buffers.normals[vi + 1] = ny;
        buffers.normals[vi + 2] = nz;
        buffers.roots[vi] = rootX;
        buffers.roots[vi + 1] = rootY;
        buffers.roots[vi + 2] = rootZ;
        buffers.env[slot] = env;
        buffers.phaseGuide[slot] = phaseG;
        buffers.phaseClump[slot] = phaseC;
        const ci = slot * 3;
        buffers.colors[ci] = col[0];
        buffers.colors[ci + 1] = col[1];
        buffers.colors[ci + 2] = col[2];
        const ui = slot * 2;
        buffers.uvs[ui] = u;
        buffers.uvs[ui + 1] = sign;
        const ti = slot * 4;
        buffers.tangents[ti] = dx;
        buffers.tangents[ti + 1] = dy;
        buffers.tangents[ti + 2] = dz;
        buffers.tangents[ti + 3] = half;
      }
      if (s + 1 < seg) {
        const a = base + s * 2;
        const ii = (written * (seg - 1) + s) * 6;
        buffers.indices[ii] = a;
        buffers.indices[ii + 1] = a + 1;
        buffers.indices[ii + 2] = a + 2;
        buffers.indices[ii + 3] = a + 1;
        buffers.indices[ii + 4] = a + 3;
        buffers.indices[ii + 5] = a + 2;
      }
    }
    written++;
  }
  buffers.strands = written;
  return written;
}

export function scalpGeometry(scalp: Scalp): {
  positions: Float32Array;
  normals: Float32Array;
  indices: Uint32Array;
} {
  const positions = scalp.pos.slice();
  const normals = scalp.nrm.slice();
  const indices = new Uint32Array(scalp.count * 3);
  for (let i = 0; i < indices.length; i++) indices[i] = i;
  return { positions, normals, indices };
}

export function guideLines(groom: Groom): Float32Array {
  const lines = new Float32Array(groom.guides.length * (CPS - 1) * 2 * 3);
  let o = 0;
  for (const g of groom.guides) {
    for (let i = 0; i < CPS - 1; i++) {
      lines[o++] = g.anim[i * 3];
      lines[o++] = g.anim[i * 3 + 1];
      lines[o++] = g.anim[i * 3 + 2];
      lines[o++] = g.anim[(i + 1) * 3];
      lines[o++] = g.anim[(i + 1) * 3 + 1];
      lines[o++] = g.anim[(i + 1) * 3 + 2];
    }
  }
  return lines;
}
