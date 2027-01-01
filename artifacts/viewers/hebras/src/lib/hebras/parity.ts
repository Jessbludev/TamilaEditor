// Huella del groom vista desde el espejo TS. Tiene que coincidir con la del
// motor nativo (tools/hebras/src/parity.rs) dentro de la tolerancia que fija
// scripts/parity.mjs. Si no coincide, el pelo del visor y el del export son
// dos pechos distintos.

import { evalStrand, generate, type Scalp, type Shape } from "./engine.ts";
import { hashU, u01 } from "./rng.ts";

export const FINGERPRINT_VERSION = 1;
export const GUIDES = 48;
export const CLUMPS = 8;
export const STRANDS = 512;
export const SAMPLE = 64;
export const SEED = 7;
export const STACKS = 22;
export const SLICES = 32;

export function referenceShape(): Shape {
  return {
    seed: SEED,
    guides: GUIDES,
    clumps: CLUMPS,
    strands: STRANDS,
    length: 0.62,
    gravity: 0.46,
    fluff: 0.74,
    clumpTight: 0.58,
    spread: 0.7,
    curl: 0.38,
  };
}

export function fingerprint(scalp: Scalp): unknown {
  const shape = referenceShape();
  const groom = generate(shape, scalp);

  const guides = groom.guides.map((g) => ({
    rest: Array.from(g.rest),
    clump: g.clump,
    phase: g.phase,
    length: g.length,
  }));

  const clumps = groom.clumps.map((c) => ({
    driver: c.driver,
    phase: c.phase,
    tightness: c.tightness,
    response: c.response,
  }));

  const instances = [];
  const tips: number[] = [];
  const pts = new Float32Array(18);
  for (let i = 0; i < Math.min(groom.instances.count, SAMPLE); i++) {
    const inst = groom.instances;
    instances.push({
      face: inst.face[i],
      bary_u: Math.round(inst.bu[i] * 65535),
      bary_v: Math.round(inst.bv[i] * 65535),
      guide0: inst.g0[i],
      guide1: inst.g1[i],
      weight0: Math.round(inst.w[i] * 255),
      clump: inst.clump[i],
      layer: inst.layer[i],
      length: inst.length[i],
      frizz: inst.frizz[i],
      curl: inst.curl[i],
      freq: inst.freq[i],
      azimuth: inst.azimuth[i],
      spread: inst.spread[i],
      width: inst.width[i],
      seed: inst.seed[i],
      u: u01(hashU(shape.seed, i, 1)),
      v: u01(hashU(shape.seed, i, 2)),
    });
    evalStrand(groom, i, 6, pts);
    tips.push(pts[15], pts[16], pts[17]);
  }

  return {
    version: FINGERPRINT_VERSION,
    seed: shape.seed,
    params: {
      guides: shape.guides,
      clumps: shape.clumps,
      strands: shape.strands,
      length: shape.length,
      gravity: shape.gravity,
      fluff: shape.fluff,
      clump_tight: shape.clumpTight,
      spread: shape.spread,
      curl: shape.curl,
    },
    scalp: {
      tris: scalp.count,
      total_area: scalp.total,
      radius: scalp.radius,
      alias_hash: aliasHash(scalp),
    },
    guides,
    clumps,
    instances,
    tips,
  };
}

/** Huella de la tabla de alias, como en el core. Diagnostico de muestreo. */
export function aliasHash(scalp: Scalp): string {
  const probBits = new Uint32Array(scalp.prob.buffer, scalp.prob.byteOffset, scalp.count);
  let h = 0xcbf29ce484222325n;
  const prime = 0x100000001b3n;
  const mask = 0xffffffffffffffffn;
  for (let i = 0; i < scalp.count; i++) {
    h = (h ^ (BigInt(probBits[i]) ^ (BigInt(i) << 32n))) & mask;
    h = (h * prime) & mask;
    h = (h ^ (BigInt(scalp.alias[i]) << 8n)) & mask;
    h = (h * prime) & mask;
  }
  return h.toString(16).padStart(16, "0");
}
