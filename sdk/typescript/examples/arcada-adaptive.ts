// bun sdk/typescript/examples/arcada-adaptive.ts target/phase12
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeArcada } from "./arcada.js";
import { cinema } from "./arcada-cinema.js";

export const adaptive = structuredClone(cinema);
const scene = adaptive.tracks[0]!.clips[0]!.scene!;
scene.temporal_tolerance = 0.018;
scene.lighting!.indirect!.reflection_tolerance = 0.025;
scene.lighting!.atmosphere!.scattering_samples = 4;

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase12";
  writeArcada(dir, adaptive);
  const quality = structuredClone(cinema);
  quality.tracks[0]!.clips[0]!.scene!.temporal_tolerance = 0.008;
  writeFileSync(join(dir, "quality.json"), JSON.stringify(quality, null, 2));
  const preview = structuredClone(adaptive);
  Object.assign(preview.output, { width: 512, height: 288 });
  writeFileSync(join(dir, "preview.json"), JSON.stringify(preview, null, 2));
  writeFileSync(join(dir, "baseline.json"), JSON.stringify(cinema, null, 2));
  const reference = structuredClone(cinema);
  reference.output = preview.output;
  writeFileSync(join(dir, "reference.json"), JSON.stringify(reference, null, 2));
}
