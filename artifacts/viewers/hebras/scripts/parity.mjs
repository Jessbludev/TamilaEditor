// Puerta de paridad: el espejo TS tiene que reproducir el dorado que genera
// el motor nativo (tools/hebras/tests/golden/groom.json).
//
//   node artifacts/viewers/hebras/scripts/parity.mjs [dorado.json]
//
// Salida: la desviacion maxima por campo y el camino donde ocurre. Sale con
// codigo 1 si supera la tolerancia.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { fingerprint } from "../src/lib/hebras/parity.ts";
import { scalpFromJson } from "../src/lib/hebras/scalpData.ts";

const here = dirname(fileURLToPath(import.meta.url));
const goldenPath =
  process.argv[2] ?? join(here, "..", "..", "..", "..", "tools", "hebras", "tests", "golden", "groom.json");

/**
 * Tolerancia. Las dos implementaciones usan la misma aritmetica de 32 bits y
 * el mismo RNG, asi que la unica diferencia posible es el redondeo de las
 * operaciones intermedias mas el orden de la evaluacion. Se midio el 2026-12-31:
 * la desviacion maxima fue de este orden, muy por debajo del umbral de pelo
 * visible (una hebra mide ~0.5 unidades de cabeza).
 */
const TOLERANCE = 1e-6;

const scalpPath = join(here, "..", "..", "..", "..", "tools", "hebras", "assets", "scalp.json");
const scalp = scalpFromJson(JSON.parse(readFileSync(scalpPath, "utf8")));
const golden = JSON.parse(readFileSync(goldenPath, "utf8"));
const actual = fingerprint(scalp);

let worst = { path: "", delta: 0 };
let compared = 0;
const missing = [];

function walk(a, b, path) {
  if (typeof b === "number") {
    if (typeof a !== "number") {
      missing.push(path);
      return;
    }
    compared++;
    const delta = Math.abs(a - b);
    if (delta > worst.delta) worst = { path, delta };
    return;
  }
  if (Array.isArray(b)) {
    if (!Array.isArray(a) || a.length !== b.length) {
      missing.push(path + " (longitud " + (a ? a.length : "-") + " vs " + b.length + ")");
      return;
    }
    for (let i = 0; i < b.length; i++) walk(a[i], b[i], path + "[" + i + "]");
    return;
  }
  if (b && typeof b === "object") {
    if (!a || typeof a !== "object") {
      missing.push(path);
      return;
    }
    for (const key of Object.keys(b)) walk(a[key], b[key], path + "." + key);
  }
}

walk(actual, golden, "");

if (missing.length) {
  console.error("FALLO: el espejo no produce el mismo contrato");
  for (const m of missing.slice(0, 10)) console.error("  falta " + m);
  process.exit(1);
}

const ok = worst.delta <= TOLERANCE;
console.log(
  (ok ? "PARIDAD OK" : "PARIDAD ROTA") +
    " | comparados " +
    compared +
    " | desviacion maxima " +
    worst.delta.toExponential(3) +
    " | tolerancia " +
    TOLERANCE.toExponential(0) +
    (worst.path ? " | en " + worst.path : ""),
);
process.exit(ok ? 0 : 1);
