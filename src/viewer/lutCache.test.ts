// The GPU look tables: keyed without strength, shared while baking, kept for a while, and the
// run-time check that turns the GPU preview off when it disagrees with the CPU.
import { beforeEach, describe, expect, it, vi } from "vitest";

const bakes = vi.hoisted(() => ({ count: 0 }));
vi.mock("../ipc", async (original) => ({
  ...(await original<typeof import("../ipc")>()),
  ipc: {
    lookLut: async () => {
      bakes.count++;
      // A 2³ table: 8 nodes × RGB.
      return new Float32Array(24).fill(0.5).buffer;
    },
  },
}));

const { cachedLut, loadLut, lutKey, gpuUsable } = await import("./lutCache");

const look = (strength: number, id: "momiji" | "sakura" = "momiji") => ({ id, strength, recipe: null });

describe("look tables for the GPU", () => {
  beforeEach(() => {
    bakes.count = 0;
  });

  it("leaves strength out of the key: the slider never re-bakes", () => {
    expect(lutKey(look(20), true)).toBe(lutKey(look(90), true));
    expect(lutKey(look(20), true)).not.toBe(lutKey(look(20), false));
    expect(lutKey(look(20), true)).not.toBe(lutKey(look(20, "sakura"), true));
  });

  it("bakes once for requests at the same time and serves the cache after", async () => {
    const a = loadLut(look(50, "sakura"), true);
    const b = loadLut(look(80, "sakura"), true);
    const [la, lb] = await Promise.all([a, b]);
    expect(bakes.count).toBe(1);
    expect(la).toBe(lb);
    expect(la.size).toBe(2);
    expect(cachedLut(lutKey(look(10, "sakura"), true))).toBe(la);
    await loadLut(look(30, "sakura"), true);
    expect(bakes.count).toBe(1);
  });

  it("keeps only the latest few tables", async () => {
    const recipes = Array.from({ length: 10 }, (_, i) => ({ id: "custom" as const, strength: 100, recipe: { exposure: i } as never }));
    for (const r of recipes) await loadLut(r, true);
    expect(cachedLut(lutKey(recipes[0], true))).toBeNull();
    expect(cachedLut(lutKey(recipes[9], true))).not.toBeNull();
  });

  it("stops using the GPU when its check fails", () => {
    expect(gpuUsable({ state: "failed", p99: 1.4, max: 3 })).toBe(false);
    expect(gpuUsable({ state: "error", message: "lost" })).toBe(false);
  });
});
