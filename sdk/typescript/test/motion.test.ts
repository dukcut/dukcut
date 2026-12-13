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
