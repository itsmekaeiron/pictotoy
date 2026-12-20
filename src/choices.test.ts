import { beforeAll, describe, expect, it, vi } from "vitest";

type Choices = typeof import("./choices");
let c: Choices;

beforeAll(async () => {
  const memory = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => memory.get(k) ?? null,
    setItem: (k: string, v: string) => void memory.set(k, v),
    removeItem: (k: string) => void memory.delete(k),
  });
  c = await import("./choices");
});

describe("remembered choices", () => {
  it("lay saved values over the defaults, ignoring ones of the wrong type", () => {
    const base = { format: "png", quality: 100, maxEdge: null as number | null, background: [255, 255, 255] };
    expect(c.withRemembered(base, { format: "jpeg", quality: "high" as unknown as number, maxEdge: 2048, background: "white" as unknown as number[] })).toEqual({
      format: "jpeg",
      quality: 100,
      maxEdge: 2048,
      background: [255, 255, 255],
    });
    expect(c.withRemembered(base, undefined)).toBe(base);
  });

  it("merge, so remembering the layout keeps the output settings", () => {
    c.rememberChoices({ settings: { format: "webp" }, output: { dir: "D:/out" } });
    c.rememberChoices({ layout: { queueCollapsed: true } });
    c.rememberChoices({ settings: { quality: 80 } });
    expect(c.readChoices()).toMatchObject({ settings: { format: "webp", quality: 80 }, output: { dir: "D:/out" }, layout: { queueCollapsed: true } });
    expect(c.layoutChoice()).toEqual({ queueCollapsed: true, inspectorWidth: c.INSPECTOR_WIDTH.initial, moreOptions: false, goalPicked: false });
  });

  it("keep the settings panel between its narrowest and widest", () => {
    expect(c.clampInspector(10)).toBe(c.INSPECTOR_WIDTH.min);
    expect(c.clampInspector(9999)).toBe(c.INSPECTOR_WIDTH.max);
    expect(c.clampInspector(Number.NaN)).toBe(c.INSPECTOR_WIDTH.initial);
    expect(c.clampInspector(300.4)).toBe(300);
  });

  it("never remember a photo's edits as an output choice", () => {
    const out = c.outputChoice({ format: "png", look: { id: "sakura" }, retouch: {}, frame: {} } as never);
    expect(Object.keys(out)).toEqual(["format"]);
  });
});
