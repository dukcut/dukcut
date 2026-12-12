import type { Project } from "../src/index.js";

const project: Project = {
  version: 1, assets: {},
  output: { width: 960, height: 540, fps: 24, background: "#030818" },
  tracks: [{ id: "world", kind: "video", clips: [{
    id: "turn", start: 0, duration: 5,
    scene: {
      camera: {
        depth: [{ t: 0, v: -0.2, ease: "in_out" }, { t: 5, v: 0.48 }],
        position: [{ t: 0, v: [0, 0], ease: "in_out" }, { t: 5, v: [0, -0.34] }],
      },
      objects: [{
        kind: "sphere", size: [0.84, 0.84, 0.84],
        tilt: [{ t: 0, v: [-15, 0] }, { t: 5, v: [-15, 86] }],
        color: "#123063", wire_color: "#72e0ff",
        wire: [{ t: 0, v: 0 }, { t: 1.2, v: 1 }, { t: 4, v: 0.1 }],
      }],
    },
  }] }],
};
console.log(JSON.stringify(project, null, 2));
