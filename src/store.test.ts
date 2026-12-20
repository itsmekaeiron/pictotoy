// The store's history: labeled entries, undo selecting the photo it was about, redo, and
// "Reset this photo". IPC is replaced so the store runs outside the app.
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./ipc", async (original) => ({
  ...(await original<typeof import("./ipc")>()),
  ipc: {
    expandPaths: async (paths: string[]) => paths,
    inspect: async () => ({ info: { width: 400, height: 300 }, metadata: {}, fileSize: 1, exifUnreadable: false }),
    preview: async () => "blob:x",
    plan: async () => ({}),
    cancelBatch: async () => {},
  },
}));

import { selectionOf } from "./selection";

type Store = typeof import("./store");
let useWorkspaceStore: Store["useWorkspaceStore"];

beforeAll(async () => {
  const memory = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => memory.get(k) ?? null,
    setItem: (k: string, v: string) => void memory.set(k, v),
    removeItem: (k: string) => void memory.delete(k),
  });
  ({ useWorkspaceStore } = await import("./store"));
});

const s = () => useWorkspaceStore.getState();
const look = (id: "sakura" | "momiji") => ({ id, strength: 100, recipe: null });

beforeEach(async () => {
  useWorkspaceStore.setState({ items: [], selectedId: null, selectedIds: [], anchorId: null, copied: null, past: [], future: [] });
  useWorkspaceStore.setState((st) => ({ settings: { ...st.settings, look: null, frame: null, quality: 100 } }));
  await s().addPaths(["C:/p/a.jpg", "C:/p/b.jpg"]);
});

const idOf = (name: string) => s().items.find((i) => i.name === name)!.id;
const titles = () => s().past.map((e) => (e.photoName ? `${e.label} · ${e.photoName}` : e.label));

describe("one history for the whole app", () => {
  it("files queue changes and edits together, each naming its photo", () => {
    s().selectItem(idOf("a.jpg"));
    s().setOwn(idOf("a.jpg"), "frame", true);
    s().setOwnFrame(idOf("a.jpg"), { quarter: 0, flipH: false, flipV: false, angle: 0, aspect: [1, 1], crop: null, anchor: "faces" });
    s().setEdit({ look: look("sakura") }, "Look: Sakura");
    s().removeItem(idOf("b.jpg"));
    expect(titles()).toEqual(["Add 2 photos", "Own framing · a.jpg", "Crop · a.jpg", "Look: Sakura · all photos", "Remove · b.jpg"]);
  });

  it("undoing a change to another photo selects that photo", () => {
    const a = idOf("a.jpg");
    s().selectItem(a);
    s().setOwn(a, "look", true);
    s().setEdit({ look: look("momiji") }, "Look: Momiji");
    s().selectItem(idOf("b.jpg"));
    s().undo();
    expect(s().selectedId).toBe(a);
    expect(s().items.find((i) => i.id === a)!.own).toEqual({ look: null });
    expect(s().notice?.message).toBe("Undid Look: Momiji · a.jpg");
    s().redo();
    expect(s().items.find((i) => i.id === a)!.own!.look).toEqual(look("momiji"));
  });

  it("a removed photo comes back where it was, and redo removes it again", () => {
    const b = idOf("b.jpg");
    s().removeItem(b);
    expect(s().items.map((i) => i.name)).toEqual(["a.jpg"]);
    s().undo();
    expect(s().items.map((i) => i.name)).toEqual(["a.jpg", "b.jpg"]);
    expect(s().selectedId).toBe(b);
    s().redo();
    expect(s().items.map((i) => i.name)).toEqual(["a.jpg"]);
  });

  it("a slider drag is one step, and a new change clears redo", () => {
    for (const quality of [90, 85, 80]) s().updateSettings({ quality });
    expect(titles()[titles().length - 1]).toBe("Quality");
    expect(s().past).toHaveLength(2);
    s().undo();
    expect(s().settings.quality).toBe(100);
    expect(s().future).toHaveLength(1);
    s().updateSettings({ verify: false });
    expect(s().future).toHaveLength(0);
  });

  it("changes that change nothing aren't filed", () => {
    s().updateSettings({ quality: 100 });
    expect(s().past).toHaveLength(1);
  });
});

describe("Reset this photo", () => {
  it("drops the photo's own edits and is itself undoable", () => {
    const a = idOf("a.jpg");
    s().selectItem(a);
    s().setOwn(a, "look", true);
    s().setEdit({ look: look("sakura") });
    s().resetPhoto(a);
    expect(s().items.find((i) => i.id === a)!.own).toBeUndefined();
    expect(titles()[titles().length - 1]).toBe("Reset · a.jpg");
    s().undo();
    expect(s().items.find((i) => i.id === a)!.own!.look).toEqual(look("sakura"));
  });
});

describe("several photos at once", () => {
  const frame = { quarter: 0, flipH: false, flipV: false, angle: 0, aspect: null, crop: { x: 0.1, y: 0.1, w: 0.5, h: 0.5 }, anchor: "faces" as const, free: true };
  const own = (name: string) => s().items.find((i) => i.name === name)!.own;
  beforeEach(async () => {
    await s().addPaths(["C:/p/c.jpg"]);
  });

  it("selects with Ctrl, Shift and Ctrl+A, and a plain click goes back to one", () => {
    s().selectItem(idOf("a.jpg"));
    s().toggleSelect(idOf("c.jpg"));
    expect(selectionOf(s()).map((i) => i.name)).toEqual(["a.jpg", "c.jpg"]);
    expect(s().selectedId).toBe(idOf("c.jpg"));
    s().selectItem(idOf("a.jpg"));
    s().selectRange(idOf("c.jpg"));
    expect(selectionOf(s())).toHaveLength(3);
    s().selectItem(idOf("b.jpg"));
    expect(selectionOf(s())).toHaveLength(1);
    s().selectAll();
    expect(selectionOf(s())).toHaveLength(3);
    s().clearSelection();
    expect(selectionOf(s()).map((i) => i.name)).toEqual(["b.jpg"]);
  });

  it("\"These 3 photos\" gives them all the shown photo's edit, and edits reach all of them", () => {
    s().selectItem(idOf("a.jpg"));
    s().selectAll();
    s().setOwn(idOf("a.jpg"), "look", true);
    s().setEdit({ look: look("momiji") }, "Look: Momiji");
    for (const n of ["a.jpg", "b.jpg", "c.jpg"]) expect(own(n)!.look).toEqual(look("momiji"));
    expect(titles().slice(-2)).toEqual(["Own look · 3 photos", "Look: Momiji · 3 photos"]);
    // Back to the default for all three, in one step.
    s().setOwn(idOf("a.jpg"), "look", false);
    for (const n of ["a.jpg", "b.jpg", "c.jpg"]) expect(own(n)).toBeUndefined();
    s().undo();
    expect(own("c.jpg")!.look).toEqual(look("momiji"));
  });

  it("a crop placed by hand is placed again on the other photos", () => {
    s().selectItem(idOf("a.jpg"));
    s().selectAll();
    s().setOwn(idOf("a.jpg"), "frame", true);
    s().setEdit({ frame }, "Crop");
    expect(own("a.jpg")!.frame).toEqual(frame);
    // 0.5 × 0.5 of a 400 × 300 photo is 200 × 150 px: 4:3, placed automatically.
    expect(own("b.jpg")!.frame).toEqual({ ...frame, free: undefined, crop: null, aspect: [4, 3] });
  });

  it("removes and resets several photos as one step each", () => {
    s().selectItem(idOf("a.jpg"));
    s().toggleSelect(idOf("b.jpg"));
    s().setOwn(idOf("b.jpg"), "look", true);
    s().resetPhotos(selectionOf(s()).map((i) => i.id));
    expect(own("a.jpg")).toBeUndefined();
    expect(own("b.jpg")).toBeUndefined();
    s().removeItems([idOf("a.jpg"), idOf("b.jpg")]);
    expect(s().items.map((i) => i.name)).toEqual(["c.jpg"]);
    expect(titles()[titles().length - 1]).toBe("Remove 2 photos");
    s().undo();
    expect(s().items.map((i) => i.name)).toEqual(["a.jpg", "b.jpg", "c.jpg"]);
  });

  it("copies one photo's edits and pastes the chosen ones on the selected photos", () => {
    const a = idOf("a.jpg");
    s().selectItem(a);
    s().setOwn(a, "look", true);
    s().setEdit({ look: look("sakura") });
    s().setOwnFrame(a, frame);
    s().copyEdits();
    s().selectItem(idOf("b.jpg"));
    s().toggleSelect(idOf("c.jpg"));
    s().pasteEdits(["look", "frame"]);
    expect(own("b.jpg")).toEqual({ look: look("sakura"), frame: { ...frame, free: undefined, crop: null, aspect: [4, 3] } });
    expect(own("c.jpg")!.look).toEqual(look("sakura"));
    expect(titles()[titles().length - 1]).toBe("Paste edits · 2 photos");
    s().undo();
    expect(own("b.jpg")).toBeUndefined();
  });
});
