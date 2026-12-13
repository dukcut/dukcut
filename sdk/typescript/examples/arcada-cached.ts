// bun sdk/typescript/examples/arcada-cached.ts target/phase10
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeArcada } from "./arcada.js";
import { lit } from "./arcada-lit.js";

export const cached = structuredClone(lit);
const indirect = cached.tracks[0]!.clips[0]!.scene!.lighting!.indirect!;
indirect.spacing = 0.065;
indirect.adaptive = 0.035;
indirect.samples = 12;

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase10";
  writeArcada(dir, cached);
  const preview = { ...cached, output: { ...cached.output, width: 960, height: 540 } };
  writeFileSync(join(dir, "preview.json"), JSON.stringify(preview, null, 2));
  writeFileSync(join(dir, "baseline.json"), JSON.stringify(lit, null, 2));
}
