// bun sdk/typescript/examples/arcada-lit.ts target/phase9
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { arcada, writeArcada } from "./arcada.js";

// Share the same camera, materials, soundtrack and timings for the A/B test.
export const lit = structuredClone(arcada);
const lighting = lit.tracks[0]!.clips[0]!.scene!.lighting!;
lighting.indirect = {
  radius: 5,
  samples: 4,
  occlusion: 0.78,
  bounce: 0.5,
  reflections: 0.94,
};
for (const point of lighting.points!) point.shadows = true;

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase9";
  writeArcada(dir, lit);
  writeFileSync(join(dir, "baseline.json"), JSON.stringify(arcada, null, 2));
}
