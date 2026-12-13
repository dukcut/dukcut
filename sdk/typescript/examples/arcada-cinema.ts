// bun sdk/typescript/examples/arcada-cinema.ts target/phase11
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { writeArcada } from "./arcada.js";
import { cached } from "./arcada-cached.js";

export const cinema = structuredClone(cached);
const clip = cinema.tracks[0]!.clips[0]!;
clip.motion_blur = { footage: true, shutter: 0.35 };
const scene = clip.scene!;
scene.temporal_samples = 4;
scene.focus = { target: 6, f_stop: 1.4, blades: 6, samples: 4 };
const lighting = scene.lighting!;
lighting.shadow_softness = 1.6;
lighting.atmosphere!.scattering = 0.65;
lighting.indirect!.reflection_samples = 4;

if (import.meta.main) {
  const dir = process.argv[2] ?? "target/phase11";
  writeArcada(dir, cinema);
  const preview = structuredClone(cinema);
  Object.assign(preview.output, { width: 512, height: 288 });
  const draft = preview.tracks[0]!.clips[0]!.scene!;
  draft.temporal_samples = 2;
  draft.focus!.samples = 2;
  draft.lighting!.indirect!.reflection_samples = 2;
  writeFileSync(join(dir, "preview.json"), JSON.stringify(preview, null, 2));
  writeFileSync(join(dir, "baseline.json"), JSON.stringify(cached, null, 2));
}
