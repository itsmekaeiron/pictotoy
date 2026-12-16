import { create } from "zustand";
import {
  ipc,
  toUiError,
  type ConvertReport,
  type ConvertSettings,
  type FormatEntry,
  type FormatId,
  type Inspection,
  type OutputSettings,
  type UiError,
  type Warning,
} from "./ipc";

export type ItemStatus = "inspecting" | "ready" | "unreadable" | "converting" | "done" | "failed" | "skipped";

export type QueueItem = {
  id: string;
  path: string;
  name: string;
  status: ItemStatus;
  inspection?: Inspection;
  thumbUrl?: string;
  warnings: Warning[];
  report?: ConvertReport;
  error?: UiError;
};

type WorkspaceStore = {
  formats: FormatEntry[];
  items: QueueItem[];
  selectedId: string | null;
  settings: ConvertSettings;
  output: OutputSettings;
  converting: boolean;
  loadFormats: () => Promise<void>;
  addPaths: (paths: string[]) => Promise<void>;
  removeItem: (id: string) => void;
  selectItem: (id: string | null) => void;
  setFormat: (format: FormatId) => void;
  updateSettings: (patch: Partial<ConvertSettings>) => void;
  updateOutput: (patch: Partial<OutputSettings>) => void;
  convert: () => Promise<void>;
};

export function basename(path: string) {
  return path.split(/[\\/]/).pop() ?? path;
}

const THUMB_EDGE = 96;

export const useWorkspaceStore = create<WorkspaceStore>((set, get) => {
  const patchItem = (id: string, patch: Partial<QueueItem>) =>
    set((state) => ({ items: state.items.map((item) => (item.id === id ? { ...item, ...patch } : item)) }));

  /** Ask Rust what each inspected item would lose with the current settings. */
  let planSeq = 0;
  const replan = async () => {
    const seq = ++planSeq;
    const ready = get().items.filter((item) => item.inspection);
    if (ready.length === 0) return;
    try {
      const plans = await ipc.plan(ready.map((item) => item.path), get().settings);
      if (seq !== planSeq) return; // a newer plan is on its way
      set((state) => ({
        items: state.items.map((item) => (plans[item.path] ? { ...item, warnings: plans[item.path] } : item)),
      }));
    } catch {
      // Planning is advisory; conversion re-plans and refuses blocked items anyway.
    }
  };

  return {
    formats: [],
    items: [],
    selectedId: null,
    settings: {
      format: "png",
      lossless: true,
      quality: 100,
      keepMetadata: true,
      stripGps: true,
      background: [255, 255, 255],
      verify: true,
    },
    output: { dir: null, template: "{name}", conflict: "rename" },
    converting: false,

    loadFormats: async () => {
      const formats = await ipc.listFormats();
      set({ formats });
    },

    addPaths: async (paths) => {
      const expanded = await ipc.expandPaths(paths);
      const known = new Set(get().items.map((item) => item.path));
      const additions: QueueItem[] = expanded
        .filter((path) => !known.has(path))
        .map((path) => ({ id: crypto.randomUUID(), path, name: basename(path), status: "inspecting", warnings: [] }));
      if (additions.length === 0) return;
      set((state) => ({ items: [...state.items, ...additions], selectedId: state.selectedId ?? additions[0].id }));

      // Inspect a few at a time so a large folder doesn't flood the decoder threads.
      const queue = [...additions];
      const worker = async () => {
        for (let item = queue.shift(); item; item = queue.shift()) {
          try {
            const inspection = await ipc.inspect(item.path);
            patchItem(item.id, { inspection, status: "ready" });
            ipc.preview(item.path, THUMB_EDGE).then(
              (thumbUrl) => patchItem(item.id, { thumbUrl }),
              () => {},
            );
          } catch (error) {
            patchItem(item.id, { status: "unreadable", error: toUiError(error) });
          }
        }
      };
      await Promise.all([worker(), worker(), worker()]);
      await replan();
    },

    removeItem: (id) => {
      const item = get().items.find((queued) => queued.id === id);
      if (!item) return;
      if (item.thumbUrl) URL.revokeObjectURL(item.thumbUrl);
      set((state) => {
        const index = state.items.findIndex((queued) => queued.id === id);
        const items = state.items.filter((queued) => queued.id !== id);
        const next = items[Math.min(index, items.length - 1)];
        return { items, selectedId: state.selectedId === id ? next?.id ?? null : state.selectedId };
      });
    },

    selectItem: (selectedId) => set({ selectedId }),

    setFormat: (format) => {
      const spec = get().formats.find((entry) => entry.id === format);
      if (!spec) return;
      // Switching format resets compression to that format's lossless-first defaults.
      set((state) => ({
        settings: { ...state.settings, format, lossless: spec.defaultLossless, quality: spec.defaultQuality },
      }));
      void replan();
    },

    updateSettings: (patch) => {
      set((state) => ({ settings: { ...state.settings, ...patch } }));
      void replan();
    },

    updateOutput: (patch) => set((state) => ({ output: { ...state.output, ...patch } })),

    convert: async () => {
      const { items, settings, output } = get();
      const runnable = items.filter(
        (item) => item.inspection && !item.warnings.some((warning) => warning.severity === "block"),
      );
      if (runnable.length === 0) return;
      set({ converting: true });
      for (const item of runnable) patchItem(item.id, { status: "converting", report: undefined, error: undefined });

      const byPath = new Map(runnable.map((item) => [item.path, item.id]));
      const unlisten = await ipc.onConvertItem(({ result }) => {
        const path = result.status === "done" ? result.report.source : result.path;
        const id = byPath.get(path);
        if (!id) return;
        if (result.status === "done") {
          patchItem(id, { status: result.report.output ? "done" : "skipped", report: result.report });
        } else {
          patchItem(id, { status: "failed", error: result.error });
        }
      });
      try {
        await ipc.convert(runnable.map((item) => item.path), settings, output);
      } catch (error) {
        const uiError = toUiError(error);
        for (const item of runnable) {
          if (get().items.find((queued) => queued.id === item.id)?.status === "converting") {
            patchItem(item.id, { status: "failed", error: uiError });
          }
        }
      } finally {
        unlisten();
        set({ converting: false });
      }
    },
  };
});
