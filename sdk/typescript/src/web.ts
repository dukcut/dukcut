// The caller owns the browser and page. No browser runtime in the SDK.
import { mkdir, rm, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Asset } from "./types.js";

/** A Playwright page or a compatible adapter. */
export interface Page {
  evaluate(expression: string): Promise<unknown>;
  screenshot(options: { type: "png"; omitBackground: boolean }): Promise<Uint8Array>;
}

/** Capture a loaded page as a static picture or a frame-addressable PNG sequence.
 * Pass a fresh directory name per take to avoid mixing frames from older exports.
 * CSS animations seek to exact times. For canvas or app state, provide seek(). */
export async function capture(page: Page, options: {
  directory: string;
  name: string;
  frames?: number;
  fps?: number;
  transparent?: boolean;
  seek?: (seconds: number, frame: number) => Promise<unknown>;
}): Promise<Asset> {
  const { directory, name, frames = 1, fps = 24, transparent = true, seek } = options;
  if (!/^[a-zA-Z0-9_-]+$/.test(name)) throw new Error("Use a simple capture name");
  if (!Number.isSafeInteger(frames) || frames < 1 || !Number.isFinite(fps) || fps <= 0)
    throw new Error("Invalid frame count or rate");
  const folder = join(directory, name);
  await mkdir(directory, { recursive: true });
  await mkdir(folder);
  try {
    for (let frame = 0; frame < frames; frame++) {
      const seconds = frame / fps;
      await seek?.(seconds, frame);
      await page.evaluate(`(async () => {
        await document.fonts.ready;
        await Promise.all(Array.from(document.images, image => image.decode()));
        for (const animation of document.getAnimations()) {
          animation.pause();
          animation.currentTime = ${seconds * 1000};
        }
      })()`);
      const bytes = await page.screenshot({ type: "png", omitBackground: transparent });
      await writeFile(join(folder, String(frame + 1).padStart(4, "0") + ".png"), bytes);
    }
  } catch (error) {
    await rm(folder, { recursive: true, force: true });
    throw error;
  }
  return frames === 1 ? { path: name + "/0001.png" } : { path: name + "/%04d.png", fps };
}
