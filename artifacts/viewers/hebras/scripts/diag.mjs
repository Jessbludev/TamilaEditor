// Diagnostico de la puerta de paridad: dice que campo concreto difiere y
// cuanto. Se usa cuando algo se mueve en el motor o en el espejo.
import { readFileSync } from "node:fs";
import { fingerprint } from "../src/lib/hebras/parity.ts";
import { scalpFromJson } from "../src/lib/hebras/scalpData.ts";

const golden = JSON.parse(readFileSync(new URL("../../../../tools/hebras/tests/golden/groom.json", import.meta.url), "utf8"));
const scalp = scalpFromJson(JSON.parse(readFileSync(new URL("../../../../tools/hebras/assets/scalp.json", import.meta.url), "utf8")));
const ts = fingerprint(scalp);

let worst = { path: "", delta: 0 };
for (let i = 0; i < golden.instances.length; i++) {
  const a = golden.instances[i];
  const b = ts.instances[i];
  for (const k of Object.keys(a)) {
    const d = Math.abs(a[k] - b[k]);
    if (d > worst.delta) worst = { path: `instances[${i}].${k}`, delta: d };
  }
}
console.log("instancias: peor", worst.path, worst.delta.toExponential(3));

let tipWorst = { i: -1, delta: 0 };
const perInstance = [];
for (let i = 0; i < golden.tips.length; i += 3) {
  let d = 0;
  for (let k = 0; k < 3; k++) d = Math.max(d, Math.abs(golden.tips[i + k] - ts.tips[i + k]));
  perInstance.push(d);
  if (d > tipWorst.delta) tipWorst = { i: i / 3, delta: d };
}
console.log("puntas: peor hebra", tipWorst.i, tipWorst.delta.toExponential(3));
console.log("hebras con mas de 1e-6:", perInstance.filter((d) => d > 1e-6).length, "de", perInstance.length);
console.log("peores cinco:", perInstance.map((d, i) => [d, i]).sort((x, y) => y[0] - x[0]).slice(0, 5).map(([d, i]) => `${i}:${d.toExponential(2)}`).join(" "));
