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

/** Add `paths` and convert the ones that can be, as one step. */
export async function addAndConvert(paths: string[], label: string) {
  const store = useWorkspaceStore.getState();
  await store.addPaths(paths, { label, exact: true });
  const wanted = new Set(paths);
  const ids = useWorkspaceStore
    .getState()
    .items.filter((i) => wanted.has(i.path))
    .map((i) => i.id);
  useWorkspaceStore.getState().retry(ids);
  return ids.length;
}

async function takeOpened() {
  const paths = await ipc.takeOpened();
  if (paths.length) await useWorkspaceStore.getState().addPaths(paths, { label: paths.length === 1 ? "Open from Explorer" : `Open ${paths.length} from Explorer` });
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
