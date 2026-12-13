// @ts-ignore: supplied by Bun.
import { expect, test } from "bun:test";
import { mkdtemp, readFile, readdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Dukcut, motion, preview, web, type Project } from "../src/index.js";

const bin = process.env.DUKCUT_BIN ?? join(import.meta.dirname, "../../../target/release/dukcut");
const cli = new Dukcut(bin);

test("arc-length paths cross segment boundaries without jumps in speed or angle", () => {
  const line = motion.follow([[[0, 0], [0, 0], [0, 0], [1, 0]], [[1, 0], [2, 0], [3, 0], [4, 0]]], 2, { rate: 4 });
  expect(line.position.map(k => k.v[0])).toEqual([0, 0.5, 1, 1.5, 2, 2.5, 3, 3.5, 4]);
  const turn = motion.follow([[[1, 0], [0.5, 0.3], [-0.5, 0.3], [-1, 0]]], 1, { aspect: 16 / 9 });
  expect(turn.position.at(-1)).toEqual({ t: 1, v: [-1, 0] });
  for (let i = 1; i < turn.rotation.length; i++)
    expect(Math.abs(turn.rotation[i]!.v - turn.rotation[i - 1]!.v)).toBeLessThan(5);
  expect(() => motion.follow([[[0,0],[NaN,0],[1,0],[1,0]]], 1)).toThrow("Invalid Bézier");
  expect(() => motion.follow([], 1)).toThrow("nonzero");
  expect(() => motion.follow([[[0,0],[0,1],[0,2],[0,3]],[[1,0],[1,1],[1,2],[1,3]]], 2)).toThrow("Disconnected");
  expect(() => motion.follow([], -1)).toThrow("duration");
});

test("a shared camera and rotating planes compile to editable tracks and a portable preview", async () => {
  const dir = await mkdtemp(join(tmpdir(), "dukcut-camera-"));
  const camera = { depth: 0.12 };
  const tracks = motion.carousel({ id: "cards", start: 0, duration: 1, camera, rate: 12 },
    ["#cc3322", "#2222ff", "#11cc22"].map(color => ({ shape: { size: [0.2, 0.5], color } })));
  expect(tracks[1]!.clips[0]!.plane!.camera).toBe(camera);
  expect(tracks.every(t => t.clips[0]!.plane!.depth_sort)).toBe(true);
  const project: Project = { version: 1, output: { width: 320, height: 180, fps: "24/1" }, assets: {}, tracks,
    markers: [{ id: "intro", at: 0, chapter: "</script><b>intro</b>" }] };
  const file = join(dir, "cards.json"), html = join(dir, "review.html");
  await writeFile(file, JSON.stringify(project));
  expect((await preview(cli, file, html)).frames).toBe(24);
  const page = await readFile(html, "utf8");
  expect(page).toContain("data:video/mp4;base64,");
  expect(page).not.toContain("</script><b>");
  expect(page).not.toContain(dir);
  expect(page).toContain('"depth"');
  await expect(preview(cli, file, file)).rejects.toThrow(".html");
}, 30000);

test("web capture samples exact times, preserves an older take and cleans failed exports", async () => {
  const dir = await mkdtemp(join(tmpdir(), "dukcut-web-"));
  const times: number[] = [];
  const scripts: string[] = [];
  const page = {
    async evaluate(script: string) { scripts.push(script); },
    async screenshot() { return new Uint8Array([times.length]); },
  };
  const options = { directory: dir, name: "demo", frames: 3, fps: 25, seek: async (s: number) => times.push(s) };
  expect(await web.capture(page, options)).toEqual({ path: "demo/%04d.png", fps: 25 });
  expect(times).toEqual([0, 0.04, 0.08]);
  expect(scripts[2]).toContain("currentTime = 80");
  expect(await readdir(join(dir, "demo"))).toHaveLength(3);
  await expect(web.capture(page, options)).rejects.toThrow();
  expect((await readFile(join(dir, "demo/0001.png")))[0]).toBe(1);
  await expect(web.capture(page, { ...options, name: "bad", seek: async () => { throw new Error("paint"); } })).rejects.toThrow("paint");
  expect(await readdir(dir)).toEqual(["demo"]);
});

test("3D travel budgets time by length and preserves exact endpoints", () => {
  const path = motion.travel([
    [[0,0,0],[0,0,1],[0,0,2],[0,0,3]],
    [[0,0,3],[3,0,3],[6,0,3],[9,0,3]],
  ], 1, {rate:4});
  expect(path.progress).toEqual([{t:0,v:0},{t:0.25,v:0.5},{t:0.5,v:2/3},{t:0.75,v:5/6},{t:1,v:1}]);
  expect(() => motion.travel([...path.segments].reverse(), 1)).toThrow("Disconnected");
  expect(() => motion.travel([[[0,0,0],[0,0,0],[0,0,0],[0,0,0]]], 1)).toThrow("nonzero");
});

test("shared elements land on a pin and sequences preserve clip timing", () => {
  const camera = { focal_mm: 24 };
  const target = motion.pin([0.5,0.25,2], 2, camera);
  const move = motion.sharedElement({position:[0,0]}, {world:[0.5,0.25,2]},
    {start:1,end:2,camera,aspect:2});
  expect(target.position).toEqual([0.5,0.5]);
  expect(move.position.at(-1)?.v).toEqual(target.position);
  expect(move.plane.depth.at(-1)?.v).toEqual(target.plane.depth);
  expect(move.plane.camera).toBe(camera);
  expect(() => motion.pin([0,0,0],0,camera)).toThrow();
  const clips = [{duration:2,asset:"a"},{duration:1,asset:"b"}];
  expect(motion.sequence(1,clips).map(c=>c.start)).toEqual([1,3]);
  expect(motion.sequence(1,clips,0.25).map(c=>c.start)).toEqual([1,1.25]);
});

test("beat pulses use local times, merge coincident hits and keep keys ordered", () => {
  const keys = motion.beatPulse([
    { time: 2.1, strength: 0.25 }, { time: 2, strength: 0.5 },
    { time: 2.1, strength: 1 }, { time: 3, strength: 1 },
  ], { start: 2, duration: 1, base: 0, peak: 2, attack: 0.1 });
  expect(keys.map(k => k.v)).toEqual([1, 0, 2, 0]);
  expect(keys.every((k, i) => !i || k.t > keys[i - 1]!.t)).toBe(true);
  expect(() => motion.beatPulse([{ time: 0, strength: 2 }], { duration: 1 })).toThrow();
});

test("a shape changes contours, color and pose with shared holds", () => {
  const a: motion.Silhouette = { path: "M0 0H10V10H0Z", size: [0.5, 0.5], color: "#ff3300", position: [0, 0] };
  const b: motion.Silhouette = { ...a, path: "M0 0L10 0L5 10Z", color: "#33ff00", position: [0.2, 0] };
  const options = { id: "mark", start: 1, duration: 2, view: [0, 0, 10, 10] as [number, number, number, number], holdIn: 0.5 };
  const clip = motion.morph(a, b, options);
  expect(clip.shape?.morph_auto).toBe(true);
  expect(clip.shape?.morph).toEqual([{ t: 0.5, v: 0, ease: "in_out_cubic" }, { t: 2, v: 1 }]);
  expect(() => motion.morph(a, b, { ...options, holdOut: 1.5 })).toThrow();
});

test("formation pairs local coordinates and staggers native springs", () => {
  const copies = motion.formation([[0,0,0], [0,1,0]], [[1,0,0], [1,1,0]],
    { frequency: 2, damping: 1, delay: 1, stagger: 0.25 });
  expect(copies[1]).toEqual({ offset: [1,1,0], spring: { from: [0,1,0], frequency: 2, damping: 1, delay: 1.25 } });
  expect(() => motion.formation([], [])).toThrow("matching");
  expect(() => motion.formation([[1,1,1]], [])).toThrow("matching");
  expect(() => motion.formation([[0,0,0]], [[0,0,0]], { damping: 2 })).toThrow("spring");
});
