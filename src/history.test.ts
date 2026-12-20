import { describe, expect, it } from "vitest";
import { MERGE_MS, changed, entryTitle, record, replay, type Entry, type Snap } from "./history";
import type { ConvertSettings } from "./ipc";
import type { QueueItem } from "./store";

const settings: ConvertSettings = {
  format: "png",
  lossless: true,
  quality: 100,
  keepMetadata: true,
  stripGps: true,
  background: [255, 255, 255],
  verify: true,
  retouch: null,
  look: null,
  upscale: null,
  maxEdge: null,
  frame: null,
  variants: [],
};

const item = (id: string, patch: Partial<QueueItem> = {}): QueueItem => ({ id, path: `C:/p/${id}.jpg`, name: `${id}.jpg`, status: "ready", warnings: [], ...patch });
const snap = (items: QueueItem[], s: Partial<ConvertSettings> = {}, selectedId: string | null = null): Snap => ({ items, settings: { ...settings, ...s }, selectedId });
const revive = (i: QueueItem): QueueItem => (i.status === "converting" ? { ...i, status: "cancelled" } : i);
const look = { id: "sakura" as const, strength: 80 };

describe("replay", () => {
  it("undoes one photo's edit without touching later edits to another", () => {
    const a = item("a");
    const b = item("b");
    const before = snap([a, b]);
    const aLooked = { ...a, own: { look } };
    const after = snap([aLooked, b]);
    // Later, b got a look of its own too, and a finished converting.
    const now = snap([{ ...aLooked, status: "done" }, { ...b, own: { look: null } }]);
    const { items } = replay(now, after, before, revive);
    expect(items[0].own).toBeUndefined();
    expect(items[0].status).toBe("done");
    expect(items[1].own).toEqual({ look: null });
  });

  it("touches only the settings the change touched", () => {
    const before = snap([], { quality: 80 });
    const after = snap([], { quality: 90 });
    const now = snap([], { quality: 90, format: "webp" });
    const { settings: s } = replay(now, after, before, revive);
    expect(s.quality).toBe(80);
    expect(s.format).toBe("webp");
  });

  it("brings a removed photo back in its place, cancelled if it was converting", () => {
    const [a, b, c] = [item("a"), item("b", { status: "converting" }), item("c")];
    const before = snap([a, b, c]);
    const after = snap([a, c]);
    const d = item("d"); // added after the removal
    const { items, removed } = replay(snap([a, c, d]), after, before, revive);
    expect(items.map((i) => i.id)).toEqual(["a", "b", "c", "d"]);
    expect(items[1].status).toBe("cancelled");
    expect(removed).toEqual([]);
  });

  it("undoing an add removes those photos, and reports them", () => {
    const a = item("a");
    const b = item("b");
    const { items, removed } = replay(snap([a, b]), snap([a, b]), snap([a]), revive);
    expect(items.map((i) => i.id)).toEqual(["a"]);
    expect(removed.map((i) => i.id)).toEqual(["b"]);
  });

  it("restores the order of a reorder", () => {
    const [a, b, c] = [item("a"), item("b"), item("c")];
    const { items } = replay(snap([c, a, b]), snap([c, a, b]), snap([a, b, c]), revive);
    expect(items.map((i) => i.id)).toEqual(["a", "b", "c"]);
  });

  it("restores the people chosen for retouching", () => {
    const people = [{ subject: { x: 0, y: 0, width: 10, height: 10 }, on: true }];
    const off = [{ ...people[0], on: false }];
    const a = item("a", { people });
    const after = { ...a, people: off };
    const { items } = replay(snap([after]), snap([after]), snap([a]), revive);
    expect(items[0].people).toBe(people);
  });
});

describe("record", () => {
  const entry = (time: number, mergeKey?: string, label = "Look"): Omit<Entry, "id"> => ({
    label,
    photoId: "a",
    photoName: "a.jpg",
    before: snap([]),
    after: snap([], { quality: time }),
    time,
    mergeKey,
  });

  it("folds a slider drag into one entry, and splits on a pause or another control", () => {
    let past = record([], entry(0, "q"), 1);
    past = record(past, entry(200, "q"), 2);
    past = record(past, entry(400, "q"), 3);
    expect(past).toHaveLength(1);
    expect(past[0].after.settings.quality).toBe(400);
    expect(past[0].before.settings.quality).toBe(100);
    past = record(past, entry(400 + MERGE_MS, "q"), 4);
    expect(past).toHaveLength(2);
    past = record(past, entry(400 + MERGE_MS + 10, "other"), 5);
    expect(past).toHaveLength(3);
    past = record(past, entry(400 + MERGE_MS + 20), 6);
    expect(past).toHaveLength(4);
  });

  it("keeps at most the last 100 entries", () => {
    let past: Entry[] = [];
    for (let i = 0; i < 130; i++) past = record(past, entry(i * 10_000), i);
    expect(past).toHaveLength(100);
    expect(past[99].id).toBe(129);
  });
});

it("names entries after their photo", () => {
  expect(entryTitle({ label: "Crop", photoName: "IMG_0412.jpg" })).toBe("Crop · IMG_0412.jpg");
  expect(entryTitle({ label: "Clear the queue", photoName: null })).toBe("Clear the queue");
});

it("sees no change when nothing history keeps moved", () => {
  const a = item("a");
  expect(changed(snap([a]), snap([{ ...a, status: "done" }]))).toBe(false);
  expect(changed(snap([a]), snap([a], { quality: 1 }))).toBe(true);
  expect(changed(snap([a]), snap([{ ...a, own: {} }]))).toBe(true);
});
