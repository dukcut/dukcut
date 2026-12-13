// Insert a two-second Cycles pass in the showcase. See docs/scenes.md.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Project } from "../src/index.js";
import { score } from "./score.js";
import { showcase } from "./showcase.js";
import { fish } from "./swimmer.js";

const dir = process.argv[2] ?? "target/cinema";
const take: Project = JSON.parse(
  readFileSync(join(dir, "harbour", "project.json"), "utf8"),
);
const shot = take.assets.shot;
if (!shot?.path || take.tracks[0]?.clips[0]?.duration !== 2) {
  throw new Error("Expected a two-second shot from bake-cycles.py");
}
const project = structuredClone(showcase());
delete project.variants;
project.assets.harbour = { ...shot, path: "harbour/" + shot.path };
const pictures = project.tracks.find((t) => t.id === "pictures")!.clips;
const water = pictures.find((c) => c.id === "water0")!.scene!;
const bubbles = water.objects.find((o) => o.emitter)!.emitter!;
bubbles.spread = [0.04, 0.02, 0.01];
bubbles.drag = 0.25;
const reef = pictures.findIndex((c) => c.id === "swim0");
// Reserve six frames at each end for the two transitions.
pictures[reef]!.duration = 2.25;
const road = pictures[reef + 1]!;
road.start = 20.75;
road.duration = 3.25;
pictures.splice(reef + 1, 0, {
  id: "city",
  asset: "harbour",
  start: 19.25,
  in: 0.25,
  duration: 1.5,
  transition: { kind: "dissolve", duration: 0.5 },
});
project.markers![4]!.at = road.start;
project.markers!.splice(4, 0, { id: "city0", at: 19.25, chapter: "Puerto" });
writeFileSync(join(dir, "score.wav"), score());
writeFileSync(join(dir, "fish.glb"), fish);
writeFileSync(join(dir, "project.json"), JSON.stringify(project, null, 2) + "\n");
