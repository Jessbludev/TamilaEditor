// El cuero que el visor usa: el mismo dato que genera el motor nativo.
// Vive en tools/hebras/assets/scalp.json y lo escribe `hebras cuero`.

import scalpJson from "../../../../../../tools/hebras/assets/scalp.json";

import { scalpFromJson, type ScalpData } from "./scalpData.ts";
import type { Scalp } from "./engine.ts";

export const scalp: Scalp = scalpFromJson(scalpJson as unknown as ScalpData);
