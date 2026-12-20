import { describe, expect, it } from "vitest";
import { applyGoal, describeOutput, GOALS, goalUnavailable, matchGoal } from "./goals";
import type { ConvertSettings, FormatEntry } from "./ipc";

const formats = ["png", "jpeg", "webp", "tiff", "jxl"].map((id) => ({ id, write: true })) as FormatEntry[];
const look = { id: "sakura", strength: 70, recipe: null };
const base = {
  format: "png",
  lossless: true,
  quality: 100,
  keepMetadata: true,
  stripGps: true,
  background: [255, 255, 255],
  verify: true,
  retouch: null,
  look,
  upscale: null,
  maxEdge: null,
  frame: null,
} as unknown as ConvertSettings;
const goal = (id: string) => GOALS.find((g) => g.id === id)!;

describe("goal cards", () => {
  it("set the output and leave the edits alone", () => {
    const next = applyGoal(goal("share"), base, formats)!;
    expect(next).toMatchObject({ format: "jpeg", lossless: false, quality: 90, keepMetadata: false, maxEdge: 2048, look });
    expect(matchGoal(next, formats)?.id).toBe("share");
    // Changing the quality by hand makes them the user's own settings.
    expect(matchGoal({ ...next, quality: 89 }, formats)).toBeNull();
    // Quality doesn't matter when lossless.
    const perfect = applyGoal(goal("perfect"), base, formats)!;
    expect(matchGoal({ ...perfect, quality: 50 }, formats)?.id).toBe("perfect");
  });

  it("each match only themselves", () => {
    for (const g of GOALS) expect(matchGoal(applyGoal(g, base, formats)!, formats)?.id).toBe(g.id);
  });

  it("fall back to a format this build can write", () => {
    const noJxl = formats.map((f) => (f.id === "jxl" ? { ...f, write: false } : f));
    expect(applyGoal(goal("perfect"), base, noJxl)?.format).toBe("png");
    const noTiff = formats.filter((f) => f.id !== "tiff");
    expect(applyGoal(goal("print"), base, noTiff)).toBeNull();
    expect(goalUnavailable(goal("print"), noTiff, null)).toMatch(/can't write/);
  });

  it("say why AI upscaling can't run instead of picking it", () => {
    expect(applyGoal(goal("bigger"), base, formats)?.upscale).toEqual({ factor: 2, model: "photo", denoise: 100 });
    expect(goalUnavailable(goal("bigger"), formats, { available: false, reason: "No GPU found." })).toBe("No GPU found.");
    expect(goalUnavailable(goal("bigger"), formats, { available: true })).toBeNull();
    expect(goalUnavailable(goal("share"), formats, { available: false })).toBeNull();
  });

  it("describe settings of the user's own in words", () => {
    expect(describeOutput(base, "PNG")).toBe("PNG, lossless · camera info kept, location removed");
    expect(describeOutput({ ...base, lossless: false, quality: 80, maxEdge: 1080, keepMetadata: false }, "WebP")).toBe(
      "WebP, quality 80 · long edge up to 1080 px · camera info and location removed",
    );
    expect(describeOutput({ ...base, upscale: { factor: 4, model: "photo", denoise: 100 }, stripGps: false }, "PNG")).toBe(
      "PNG, lossless · 4× larger with AI · camera info and location kept",
    );
  });

  it("name the Convert button after the goal", () => {
    expect(goal("share").action("12 photos")).toBe("Convert 12 photos for sharing");
    expect(goal("smaller").action("1 photo")).toBe("Make 1 photo smaller");
  });
});
