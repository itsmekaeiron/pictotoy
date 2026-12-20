// Photos from a watched folder: added and converted in one step, with the current settings.
import { beforeAll, describe, expect, it, vi } from "vitest";

const started: { paths: string[]; settings: { variants: unknown[] } }[] = [];
vi.mock("./ipc", async (original) => ({
  ...(await original<typeof import("./ipc")>()),
  ipc: {
    expandPaths: async (paths: string[]) => paths.flatMap((p) => (p === "C:/e" ? ["C:/e/a.jpg", "C:/e/b.jpg"] : [p])),
    inspect: async () => ({ info: { width: 400, height: 300 }, metadata: {}, fileSize: 1, exifUnreadable: false }),
    preview: async () => "blob:x",
    plan: async () => ({}),
    startBatch: async (paths: string[], settings: { variants: unknown[] }) => {
      started.push({ paths, settings });
      return 1;
    },
  },
}));

let watching: typeof import("./watching");
let store: typeof import("./store");

beforeAll(async () => {
  const memory = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => memory.get(k) ?? null,
    setItem: (k: string, v: string) => void memory.set(k, v),
    removeItem: (k: string) => void memory.delete(k),
  });
  store = await import("./store");
  watching = await import("./watching");
});

describe("a watched folder", () => {
  it("adds the new photos and converts just those", async () => {
    await store.useWorkspaceStore.getState().addPaths(["C:/w/old.jpg"]);
    const n = await watching.addAndConvert(["C:/w/new1.jpg", "C:/w/new2.png"], "Add 2 from the watched folder");
    expect(n).toBe(2);
    const items = store.useWorkspaceStore.getState().items;
    expect(items.map((i) => i.path)).toEqual(["C:/w/old.jpg", "C:/w/new1.jpg", "C:/w/new2.png"]);
    await vi.waitFor(() => expect(started.flatMap((b) => b.paths)).toEqual(["C:/w/new1.jpg", "C:/w/new2.png"]));
    const past = store.useWorkspaceStore.getState().past;
    expect(past[past.length - 1]?.label).toBe("Add 2 from the watched folder");
  });

  it("converts the photos in a folder chosen in Explorer", async () => {
    started.length = 0;
    const n = await watching.addAndConvert(["C:/e"], "Convert from Explorer", { folders: true });
    expect(n).toBe(2);
    await vi.waitFor(() => expect(started.flatMap((b) => b.paths)).toEqual(["C:/e/a.jpg", "C:/e/b.jpg"]));
  });
});
