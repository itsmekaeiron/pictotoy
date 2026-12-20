// Watching a folder: photos that arrive in it are added and converted with the current settings.
// Also files opened from Explorer ("Convert with Pictotoy") or dropped on the app's icon.
import { create } from "zustand";
import { readChoices, rememberChoices } from "./choices";
import { ipc } from "./ipc";
import { useWorkspaceStore } from "./store";

export const useWatching = create<{ folder: string | null; converted: number }>(() => ({ folder: null, converted: 0 }));

/** The folder watched last, to offer again. */
export const lastWatched = () => readChoices().watchFolder ?? null;

export async function watchFolder(folder: string | null) {
  try {
    const now = await ipc.watchFolder(folder);
    useWatching.setState({ folder: now, converted: 0 });
    if (folder) rememberChoices({ watchFolder: folder });
  } catch {
    useWatching.setState({ folder: null });
    useWorkspaceStore.getState().notify("That folder can't be watched.");
  }
}

/**
 * Add `paths` and convert the ones that can be, as one step. With `folders`, a folder among
 * them brings in the photos inside it.
 */
export async function addAndConvert(paths: string[], label: string, { folders = false } = {}) {
  const before = new Set(useWorkspaceStore.getState().items.map((i) => i.id));
  await useWorkspaceStore.getState().addPaths(paths, { label, exact: !folders });
  const wanted = new Set(paths);
  // The files named (even ones already in the queue) and whatever was just added for them.
  const ids = useWorkspaceStore
    .getState()
    .items.filter((i) => wanted.has(i.path) || !before.has(i.id))
    .map((i) => i.id);
  useWorkspaceStore.getState().retry(ids);
  return ids.length;
}

/** Files chosen with "Convert with Pictotoy" in Explorer: converted with the current settings. */
async function takeOpened() {
  const paths = await ipc.takeOpened();
  if (paths.length) await addAndConvert(paths, paths.length === 1 ? "Convert from Explorer" : `Convert ${paths.length} from Explorer`, { folders: true });
}

/** Listen for watched-folder arrivals and files opened from outside. Returns a stop function. */
export function listenOutside(): () => void {
  let stopped = false;
  const unlisten: (() => void)[] = [];
  void (async () => {
    try {
      const { listen } = await import("@tauri-apps/api/event");
      const found = await listen<string[]>("watch://found", (e) => {
        const paths = e.payload;
        void addAndConvert(paths, paths.length === 1 ? "Add from the watched folder" : `Add ${paths.length} from the watched folder`).then((n) =>
          useWatching.setState((s) => ({ converted: s.converted + n })),
        );
      });
      const opened = await listen("open-paths", () => void takeOpened());
      if (stopped) {
        found();
        opened();
      } else unlisten.push(found, opened);
      await takeOpened();
    } catch {
      // Not running in the app (tests).
    }
  })();
  return () => {
    stopped = true;
    unlisten.forEach((u) => u());
  };
}
