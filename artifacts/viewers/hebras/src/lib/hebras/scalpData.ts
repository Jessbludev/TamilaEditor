// El cuero como dato. El motor lo escribe (hebras cuero) y el visor lo lee.
// Los dos lados muestrean las mismas caras porque la tabla de alias sale de
// las mismas areas: sin esto, Rust (libm) y el espejo TS (V8) se separaban en
// el ultimo bit de un seno y una hebra caia en la cara de al lado.

import type { Scalp } from "./engine.ts";

export type ScalpData = {
  version: number;
  ellipsoid: number[] | null;
  tris: number;
  positions: number[];
  normals: number[];
};

function f32(x: number): number {
  return Math.fround(x);
}

/** Area de un triangulo, con el mismo orden de operaciones que el core. */
function triArea(p: Float32Array, o: number): number {
  const ax = f32(p[o + 3] - p[o]);
  const ay = f32(p[o + 4] - p[o + 1]);
  const az = f32(p[o + 5] - p[o + 2]);
  const bx = f32(p[o + 6] - p[o]);
  const by = f32(p[o + 7] - p[o + 1]);
  const bz = f32(p[o + 8] - p[o + 2]);
  const cx = f32(f32(ay * bz) - f32(az * by));
  const cy = f32(f32(az * bx) - f32(ax * bz));
  const cz = f32(f32(ax * by) - f32(ay * bx));
  const cl = f32(f32(f32(f32(cx * cx) + f32(cy * cy)) + f32(cz * cz)));
  return f32(f32(Math.sqrt(cl)) * 0.5);
}

export function scalpFromJson(doc: ScalpData): Scalp {
  const count = doc.tris;
  const pos = new Float32Array(count * 9);
  const nrm = new Float32Array(count * 9);
  for (let i = 0; i < count * 9; i++) {
    pos[i] = f32(doc.positions[i]);
    nrm[i] = f32(doc.normals[i]);
  }
  const areas = new Float32Array(count);
  let total = 0;
  for (let t = 0; t < count; t++) {
    const a = triArea(pos, t * 9);
    areas[t] = a;
    total = f32(total + a);
  }
  const prob = new Float32Array(count);
  const alias = new Uint32Array(count);
  const small: number[] = [];
  const large: number[] = [];
  const scale = f32(count / total);
  for (let i = 0; i < count; i++) {
    prob[i] = f32(areas[i] * scale);
    (prob[i] < 1 ? small : large).push(i);
  }
  // Mismo bucle que el core: saca de las dos listas antes de comprobar, asi
  // que el elemento sobrante se pierde igual que en Rust.
  for (;;) {
    const s = small.pop();
    const l = large.pop();
    if (s === undefined || l === undefined) break;
    alias[s] = l;
    prob[l] = f32(f32(prob[l] + prob[s]) - 1);
    (prob[l] < 1 ? small : large).push(l);
  }
  for (const i of small) prob[i] = 1;
  for (const i of large) prob[i] = 1;
  const e = doc.ellipsoid;
  const ellipsoid: [number, number, number] = e
    ? [f32(e[3]), f32(e[4]), f32(e[5])]
    : [0.9, 1.08, 0.86];
  const radius = e
    ? f32(f32(f32(e[3] + e[4]) + e[5]) * (1 / 3))
    : f32(f32(f32(0.9 + 1.08) + 0.86) * (1 / 3));
  return { pos, nrm, count, prob, alias, total, radius, ellipsoid };
}
