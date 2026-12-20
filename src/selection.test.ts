import { describe, expect, it } from "vitest";
import { NO_FRAME } from "./frame";
import { frameFor, isSelected, pastedEdits, rangeIds, ratioOf, selectionCount, selectionOf, toggleIn, type CopiedEdits } from "./selection";

const items = ["a", "b", "c", "d", "e"].map((id) => ({ id }));
const ids = (list: { id: string }[]) => list.map((i) => i.id);

describe("the selection", () => {
  it("is the shown photo alone unless the set includes it", () => {
    expect(ids(selectionOf({ items, selectedId: "b", selectedIds: [] }))).toEqual(["b"]);
    // Something else selected a photo outside the set (undo, the next photo).
    expect(ids(selectionOf({ items, selectedId: "e", selectedIds: ["a", "b"] }))).toEqual(["e"]);
    expect(selectionOf({ items, selectedId: null, selectedIds: ["a"] })).toEqual([]);
  });

  it("lists the set in queue order, without photos that are gone", () => {
    const s = { items, selectedId: "d", selectedIds: ["d", "zz", "a"] };
    expect(ids(selectionOf(s))).toEqual(["a", "d"]);
    expect(selectionCount(s)).toBe(2);
    expect(isSelected(s, "a")).toBe(true);
    expect(isSelected(s, "b")).toBe(false);
  });

  it("selects a range from the anchor either way (Shift-click)", () => {
    expect(rangeIds(items, "b", "d")).toEqual(["b", "c", "d"]);
    expect(rangeIds(items, "d", "b")).toEqual(["b", "c", "d"]);
    expect(rangeIds(items, null, "c")).toEqual(["c"]);
  });

  it("adds and drops photos (Ctrl-click), never leaving nothing selected", () => {
    expect(toggleIn(items, ["a"], "a", "c")).toEqual({ ids: ["a", "c"], shown: "c" });
    expect(toggleIn(items, ["a", "c"], "a", "c")).toEqual({ ids: ["a"], shown: "a" });
    // Dropping the shown photo shows the nearest one still selected.
    expect(toggleIn(items, ["a", "c", "e"], "c", "c").shown).toBe("a");
    expect(toggleIn(items, ["d"], "d", "d")).toEqual({ ids: ["d"], shown: "d" });
  });
});

describe("pasting edits", () => {
  it("names a crop's shape with small numbers when there's one", () => {
    expect(ratioOf(6000, 4000)).toEqual([3, 2]);
    expect(ratioOf(1080, 1350)).toEqual([4, 5]);
    expect(ratioOf(1234, 987)).toEqual([5, 4]); // within 0.5%
  });

  it("places a hand-made crop again on another photo, keeping its shape", () => {
    const crop = { x: 0.1, y: 0.2, w: 0.5, h: 0.5 };
    // A free crop on a 4000 × 2000 photo: 2000 × 1000 px, 2:1.
    expect(frameFor({ ...NO_FRAME, crop, free: true }, { width: 4000, height: 2000 })).toEqual({ ...NO_FRAME, crop: null, aspect: [2, 1] });
    // Turned a quarter, the same fractions are 1000 × 2000 px.
    expect(frameFor({ ...NO_FRAME, quarter: 1, crop }, { width: 4000, height: 2000 })?.aspect).toEqual([1, 2]);
    // A preset shape is kept as it is; turns and straightening carry over.
    expect(frameFor({ ...NO_FRAME, aspect: [4, 5], angle: 3, crop }, { width: 10, height: 10 })).toEqual({ ...NO_FRAME, aspect: [4, 5], angle: 3, crop: null });
    expect(frameFor(null)).toBeNull();
  });

  it("gives each photo the copied edits it was asked for", () => {
    const frame = { ...NO_FRAME, aspect: [1, 1] as [number, number], crop: { x: 0, y: 0, w: 0.5, h: 0.5 } };
    const copied: CopiedEdits = {
      fromId: "a",
      fromName: "a.jpg",
      size: { width: 100, height: 100 },
      edits: { look: { id: "momiji", strength: 70, recipe: null }, retouch: null, frame },
    };
    expect(pastedEdits(copied, ["look"], "b")).toEqual({ look: copied.edits.look });
    expect(pastedEdits(copied, ["frame", "retouch"], "b")).toEqual({ frame: { ...frame, crop: null }, retouch: null });
    expect(pastedEdits(copied, ["frame"], "a")).toEqual({ frame });
  });
});
