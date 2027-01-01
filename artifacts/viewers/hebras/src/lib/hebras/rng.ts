// RNG de 64 bits, replica exacta de hebras/src/math.rs.
//
// El motor nativo usa splitmix64 y saca 24 bits de cada hash. Este modulo
// reproduce esas operaciones con aritmetica de 32 bits (sin BigInt) para que
// el espejo produzca el MISMO pelo, no un pelo parecido.
//
// Verificado contra los vectores que suelta `hebras vectores`.

const K_GOLDEN = [0x7f4a7c15, 0x9e3779b9]; // 0x9E3779B97F4A7C15
const K_MIX1 = [0x1ce4e5b9, 0xbf58476d]; // 0xBF58476D1CE4E5B9
const K_MIX2 = [0x133111eb, 0x94d049bb]; // 0x94D049BB133111EB
const K_INDEX = [0xd192ed03, 0xd1b54a32]; // 0xD1B54A32D192ED03

/** Registros de resultado: los numeros de 64 bits viajan en dos mitades. */
export type U64 = readonly [lo: number, hi: number];

/** Producto de 64 bits con limbs de 16: devuelve los 64 bits bajos. */
function mul64(aLo: number, aHi: number, bLo: number, bHi: number): U64 {
  const a0 = aLo & 0xffff;
  const a1 = aLo >>> 16;
  const a2 = aHi & 0xffff;
  const a3 = aHi >>> 16;
  const b0 = bLo & 0xffff;
  const b1 = bLo >>> 16;
  const b2 = bHi & 0xffff;
  const b3 = bHi >>> 16;
  const c0 = a0 * b0;
  const c1 = a1 * b0 + a0 * b1;
  const c2 = a2 * b0 + a1 * b1 + a0 * b2;
  const c3 = a3 * b0 + a2 * b1 + a1 * b2 + a0 * b3;
  // El acarreo se calcula con division entera: los productos parciales pasan
  // de 2^32 y un desplazamiento de 32 bits perderia el acarreo.
  const t1 = c1 + Math.floor(c0 / 65536);
  const t2 = c2 + Math.floor(t1 / 65536);
  const t3 = c3 + Math.floor(t2 / 65536);
  const lo = ((t1 % 65536) * 65536 + (c0 % 65536)) >>> 0;
  const hi = ((t3 % 65536) * 65536 + (t2 % 65536)) >>> 0;
  return [lo, hi];
}

function add64(aLo: number, aHi: number, bLo: number, bHi: number): U64 {
  const sum = aLo + bLo;
  const lo = sum >>> 0;
  const carry = sum >= 4294967296 ? 1 : 0;
  const hi = (aHi + bHi + carry) >>> 0;
  return [lo, hi];
}

function xor64(aLo: number, aHi: number, bLo: number, bHi: number): U64 {
  return [(aLo ^ bLo) >>> 0, (aHi ^ bHi) >>> 0];
}

/** Desplazamiento logico a la derecha sobre 64 bits. */
function shr64(lo: number, hi: number, n: number): U64 {
  if (n === 0) return [lo >>> 0, hi >>> 0];
  if (n >= 32) return [0, hi >>> n];
  return [(lo >>> n) | ((hi << (32 - n)) >>> 0), hi >>> n];
}

/** splitmix64, igual que en math.rs. */
export function splitmix(xLo: number, xHi: number): U64 {
  const [aLo, aHi] = add64(xLo >>> 0, xHi >>> 0, K_GOLDEN[0], K_GOLDEN[1]);
  let [zLo, zHi] = xor64(aLo, aHi, ...shr64(aLo, aHi, 30));
  [zLo, zHi] = mul64(zLo, zHi, K_MIX1[0], K_MIX1[1]);
  [zLo, zHi] = xor64(zLo, zHi, ...shr64(zLo, zHi, 27));
  [zLo, zHi] = mul64(zLo, zHi, K_MIX2[0], K_MIX2[1]);
  return xor64(zLo, zHi, ...shr64(zLo, zHi, 31));
}

/** hash_u(seed, i, lane) de math.rs. */
export function hashU(seed: number, i: number, lane: number): U64 {
  const im = mul64(i >>> 0, 0, K_INDEX[0], K_INDEX[1]);
  const lm = mul64(lane >>> 0, 0, K_MIX2[0], K_MIX2[1]);
  let [xLo, xHi] = xor64(seed >>> 0, 0, im[0], im[1]);
  [xLo, xHi] = xor64(xLo, xHi, lm[0], lm[1]);
  return splitmix(xLo, xHi);
}

/** u01: los 24 bits altos del hash, como float de 32 bits. */
export function u01(h: U64): number {
  return Math.fround((h[1] >>> 8) * (1 / 16777216));
}

/** signed: u01 en [-1, 1]. */
export function signed(h: U64): number {
  return u01(h) * 2 - 1;
}
