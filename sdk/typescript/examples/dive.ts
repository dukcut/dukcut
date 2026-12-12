import type { Project } from "../src/index.js";

export const project: Project = {
  version: 1,
  assets: {},
  output: { width: 640, height: 360, fps: 24 },
  tracks: [{
    id: "sea", kind: "video", clips: [{
      id: "dive", start: 0, duration: 9,
      scene: {
        camera: {
          position: [{t: 0, v: [0, -0.27], ease: "in_out"}, {t: 7, v: [0.15, 0.38]}],
          tilt: [{t: 0, v: [-10, 0]}, {t: 7, v: [18, 4]}],
          near: 0.04,
        },
        fog: {
          color: [{t: 2.5, v: "#92cbef"}, {t: 4.3, v: "#026689"}, {t: 8, v: "#023358"}],
          density: [{t: 2, v: 0.12}, {t: 5, v: 0.72}],
          rays: [{t: 3, v: 0}, {t: 5, v: 0.88}],
        },
        lighting: {direction: [-0.5, -0.6, 0.65], sky: "#b5f4ff", ground: "#047daa", bloom: 0.4},
        objects: [
          {kind: "water", size: [9, 1, 7], depth: 1, double_sided: true,
            color: "#087897", material: {metallic: 0.48, roughness: 0.24, rim: 0.32, rim_color: "#8ceeff"}},
          {kind: "particles", size: [3, 1.6, 2.8], depth: 0.3, position: [0, 1.05],
            color: "#c0faff", opacity: 0.68,
            emitter: {seed: 298, rate: 290, life: 5, velocity: [0.036, -0.065, 0], gravity: [0,-0.004,0], radius: 0.009}},
        ],
      },
    }],
  }],
};
if (import.meta.main) console.log(JSON.stringify(project, null, 2));
