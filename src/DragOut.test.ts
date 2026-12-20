import { describe, expect, it } from "vitest";
import { dragOutPaths } from "./DragOut";
import { isSample } from "./Sample";

const row = (id: string, output?: string, status: "done" | "queued" = output ? "done" : "queued") =>
  ({ id, status, report: output ? { output } : undefined }) as Parameters<typeof dragOutPaths>[0]["items"][number];

describe("dragging converted files out", () => {
  const items = [row("a", "C:/out/a.jpg"), row("b", "C:/out/b.webp"), row("c"), row("d", "C:/out/d.png")];

  it("carries the one row when it isn't in a selection", () => {
    expect(dragOutPaths({ items, selectedId: "b", selectedIds: ["b"] }, "a")).toEqual(["C:/out/a.jpg"]);
  });

  it("carries every converted file in the selection, in queue order", () => {
    expect(dragOutPaths({ items, selectedId: "d", selectedIds: ["d", "c", "a"] }, "a")).toEqual(["C:/out/a.jpg", "C:/out/d.png"]);
  });

  it("carries the other versions saved too", () => {
    const withVersions = {
      ...row("v", "C:/out/v.png"),
      report: { output: "C:/out/v.png", variants: [{ output: "C:/out/v-web.webp" }, { output: null }, { output: "C:/out/v-square.jpg" }] },
    } as unknown as ReturnType<typeof row>;
    expect(dragOutPaths({ items: [withVersions], selectedId: null, selectedIds: [] }, "v")).toEqual(["C:/out/v.png", "C:/out/v-web.webp", "C:/out/v-square.jpg"]);
  });

  it("carries nothing from a row that isn't converted", () => {
    expect(dragOutPaths({ items, selectedId: "c", selectedIds: ["a", "c"] }, "c")).toEqual([]);
    expect(dragOutPaths({ items: [row("x", "C:/x.jpg", "queued")], selectedId: null, selectedIds: [] }, "x")).toEqual([]);
  });
});

describe("the sample photo", () => {
  it("is recognised wherever Pictures is", () => {
    expect(isSample("C:\\Users\\kim\\Pictures\\Pictotoy\\Sample\\Lake Khovsgol.jpg")).toBe(true);
    expect(isSample("/home/kim/Pictures/Pictotoy/Sample/lake khovsgol.JPG")).toBe(true);
    expect(isSample("C:\\Users\\kim\\Pictures\\Lake Khovsgol.jpg")).toBe(false);
    expect(isSample(undefined)).toBe(false);
  });
});
