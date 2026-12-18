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
  useWorkspaceStore.setState({ items: [], selectedId: null, past: [], future: [] });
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
