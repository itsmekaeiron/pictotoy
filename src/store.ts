import { openUrl } from "@tauri-apps/plugin-opener";
import { create } from "zustand";
import { perf } from "./perf";
import {
  ipc,
  toUiError,
  type ConvertReport,
  type ConvertSettings,
  type UpdateInfo,
  type UpscalerStatus,
  type FormatEntry,
  type FormatId,
  type Inspection,
  type ItemEvent,
  type LookSettings,
  type RetouchSettings,
  type FrameSettings,
  type OutputSettings,
  type Stage,
  type Subject,
  type UiError,
  type Warning,
} from "./ipc";
import { deleteCustomPreset, loadCustomPresets, saveCustomPreset, type Preset } from "./presets";

export type ItemStatus =
  | "inspecting"
  | "ready"
  | "unreadable"
  | "queued"
  | "converting"
  | "done"
  | "failed"
  | "skipped"
  | "cancelled";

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
  /** 0–1 while queued or converting. */
  progress?: number;
  stage?: Stage;
  /** Waiting at a checkpoint because the batch is paused. */
  paused?: boolean;
  batchId?: number;
  /** Part of the current (or last) run, for the overall progress and summary. */
  inRun?: boolean;
  /** The settings (as JSON, with the people retouched) of the run that produced `report`. */
  convertedWith?: string;
  /** The faces found in the photo, each chosen for retouching or not; undefined until detected. */
  people?: Person[];
  /** Faces are being looked for. */
  detecting?: boolean;
  /** This photo's own look, retouch and/or frame, in place of the defaults (a key that's absent follows them). */
  own?: OwnEdits;
};

export type OwnEdits = { look?: LookSettings | null; retouch?: RetouchSettings | null; frame?: FrameSettings | null };
export type EditKey = keyof OwnEdits;

/** Whether `item` has its own `key` (look, retouch or frame) rather than the default. */
export const hasOwn = (item: QueueItem | null | undefined, key: EditKey) => item?.own?.[key] !== undefined;

/** The settings `item` is converted with: the defaults, with its own look, retouch and frame if it has them. */
export function settingsFor(settings: ConvertSettings, item: QueueItem | null | undefined): ConvertSettings {
  if (!item?.own) return settings;
  return {
    ...settings,
    look: item.own.look !== undefined ? item.own.look : settings.look,
    retouch: item.own.retouch !== undefined ? item.own.retouch : settings.retouch,
    frame: item.own.frame !== undefined ? item.own.frame : settings.frame,
  };
}

/** The look, retouch and frame to send for `item` when it has its own, else null. */
function photoEdits(settings: ConvertSettings, item: QueueItem) {
  if (!hasOwn(item, "look") && !hasOwn(item, "retouch") && !hasOwn(item, "frame")) return null;
  const s = settingsFor(settings, item);
  return { look: s.look, retouch: s.retouch, frame: s.frame };
}

/** The look and retouch that the panels show and change: the selected photo's own, or the defaults. */
export function editsInView(state: { settings: ConvertSettings; items: QueueItem[]; selectedId: string | null }) {
  return settingsFor(state.settings, state.items.find((i) => i.id === state.selectedId));
}

export type Person = { subject: Subject; on: boolean; /** Drawn by the user rather than detected. */ drawn?: boolean };

/** The people to retouch in an item, or null when its faces aren't known yet (they're then detected). */
export function chosenSubjects(item: QueueItem): Subject[] | null {
  return item.people ? item.people.filter((p) => p.on).map((p) => p.subject) : null;
}

/** What a conversion of `item` with `settings` depends on, as a comparable string. */
export function runKey(settings: ConvertSettings, item: QueueItem) {
  const subjects = settings.retouch ? chosenSubjects(item) : null;
  return JSON.stringify(subjects ? { ...settings, subjects } : settings);
}

type Snapshot = { items: QueueItem[]; selectedId: string | null };

type WorkspaceStore = {
  formats: FormatEntry[];
  items: QueueItem[];
  selectedId: string | null;
  settings: ConvertSettings;
  /** Whether AI upscaling can run (null until the GPU probe answers). */
  upscaler: UpscalerStatus | null;
  output: OutputSettings;
  /** Batches still running in Rust. */
  batchIds: number[];
  paused: boolean;
  history: Snapshot[];
  /** Compare view on (the canvas shows original | result). */
  compare: boolean;
  paletteOpen: boolean;
  customPresets: Preset[];
  /** A short message for the status toast. */
  notice: { id: number; message: string; action?: { label: string; run: () => void } } | null;
  aboutOpen: boolean;
  /** Check for updates once a day (off unless the user turns it on). */
  autoUpdateCheck: boolean;
  update: { checking: boolean; info?: UpdateInfo; error?: string; checkedAt?: number };
  setAboutOpen: (open: boolean) => void;
  setAutoUpdateCheck: (on: boolean) => void;
  checkForUpdate: (quiet?: boolean) => Promise<void>;
  setCompare: (compare: boolean | ((current: boolean) => boolean)) => void;
  setPaletteOpen: (open: boolean) => void;
  notify: (message: string, action?: { label: string; run: () => void }) => void;
  /** Replace all settings at once (presets). */
  applySettings: (settings: ConvertSettings) => void;
  savePreset: (name: string) => string;
  deletePreset: (id: string) => void;
  /** Queue what the clipboard holds: copied files, or a copied picture. */
  paste: () => Promise<void>;
  init: () => () => void;
  addPaths: (paths: string[]) => Promise<void>;
  removeItem: (id: string) => void;
  clearQueue: () => void;
  selectItem: (id: string | null) => void;
  selectAdjacent: (delta: number) => void;
  /** Call once when a drag reorder starts, so the whole drag is one undo step. */
  beginReorder: () => void;
  reorder: (items: QueueItem[]) => void;
  moveSelected: (delta: number) => void;
  undo: () => void;
  setFormat: (format: FormatId) => void;
  updateSettings: (patch: Partial<ConvertSettings>) => void;
  updateOutput: (patch: Partial<OutputSettings>) => void;
  /** Change the look, retouch or frame: the selected photo's own if it has one, otherwise the default. */
  setEdit: (patch: Partial<Pick<ConvertSettings, "look" | "retouch" | "frame">>) => void;
  /** Give one photo this frame as its own (placing a crop by hand is always about one photo). */
  setOwnFrame: (id: string, frame: FrameSettings | null) => void;
  /** Put a photo's framing back as it was (`own` undefined: it follows the default again). */
  restoreFrame: (id: string, own: FrameSettings | null | undefined, fallback: FrameSettings | null) => void;
  /** Give a photo its own look or retouch (starting from the default), or return it to the default. */
  setOwn: (id: string, key: EditKey, own: boolean) => void;
  /** Make a photo's own look (or retouch) the default, for every photo without one of its own. */
  useForAll: (id: string, key: EditKey) => void;
  /** Look for faces in an item (once; later calls do nothing). */
  detectFaces: (id: string) => Promise<void>;
  /** Choose (or leave out) one person, or everyone with `index` null. */
  choosePerson: (id: string, index: number | null, on: boolean) => void;
  /** Add a face the detector missed. */
  addPerson: (id: string, subject: Subject) => void;
  removePerson: (id: string, index: number) => void;
  /** Convert pending items; with `again`, also re-convert finished ones. During a run, adds only new items. */
  convert: (again?: boolean) => Promise<void>;
  retry: (ids: string[]) => Promise<void>;
  pause: () => void;
  resume: () => void;
  cancelAll: () => void;
};

export function basename(path: string) {
  const name = path.split(/[\\/]/).pop() ?? path;
  // One page of a document is queued as `file.pdf#page=3`.
  return name.replace(/#page=\d+$/, "");
}

/** The page number of a queued document page (`file.pdf#page=3`), or null. */
export function pageOf(path: string) {
  const page = /#page=(\d+)$/.exec(path);
  return page ? Number(page[1]) : null;
}

export const isActive = (item: QueueItem) => item.status === "queued" || item.status === "converting";
export const isRunnable = (item: QueueItem) =>
  !!item.inspection && !isActive(item) && !item.warnings.some((w) => w.severity === "block");
/** Runnable and not yet converted (or skipped) in an earlier run. */
export const isPending = (item: QueueItem) => isRunnable(item) && item.status !== "done" && item.status !== "skipped";

const THUMB_EDGE = 96;
const UPDATE_INTERVAL = 24 * 60 * 60 * 1000;
const UPDATE_KEY = "pictotoy.updates.v1";

type UpdatePrefs = { auto: boolean; checkedAt?: number };

function readUpdatePrefs(): UpdatePrefs {
  try {
    const prefs = JSON.parse(localStorage.getItem(UPDATE_KEY) ?? "{}");
    return { auto: prefs.auto === true, checkedAt: typeof prefs.checkedAt === "number" ? prefs.checkedAt : undefined };
  } catch {
    return { auto: false };
  }
}

function writeUpdatePrefs(prefs: UpdatePrefs) {
  localStorage.setItem(UPDATE_KEY, JSON.stringify(prefs));
}
const HISTORY_LIMIT = 50;

export const useWorkspaceStore = create<WorkspaceStore>((set, get) => {
  const patchItem = (id: string, patch: Partial<QueueItem>) =>
    set((state) => ({ items: state.items.map((item) => (item.id === id ? { ...item, ...patch } : item)) }));

  const remember = () =>
    set((state) => ({
      history: [...state.history.slice(-(HISTORY_LIMIT - 1)), { items: state.items, selectedId: state.selectedId }],
    }));

  /** Ask Rust what each inspected item would lose with the current settings. */
  let planSeq = 0;
  let replanTimer: ReturnType<typeof setTimeout> | undefined;
  const replan = async () => {
    const seq = ++planSeq;
    const ready = get().items.filter((item) => item.inspection);
    if (ready.length === 0) return;
    try {
      const { settings } = get();
      const edits: Record<string, ReturnType<typeof photoEdits>> = {};
      for (const item of ready) {
        const own = photoEdits(settings, item);
        if (own) edits[item.path] = own;
      }
      const plans = await ipc.plan(
        ready.map((item) => item.path),
        settings,
        edits,
      );
      if (seq !== planSeq) return; // a newer plan is on its way
      set((state) => ({
        items: state.items.map((item) => (plans[item.path] ? { ...item, warnings: plans[item.path] } : item)),
      }));
    } catch {
      // Planning is advisory; conversion re-plans and refuses blocked items anyway.
    }
  };

  // Progress events can arrive hundreds per second; apply them once per frame.
  let pending: ItemEvent[] = [];
  let frame = 0;
  const flush = () => {
    frame = 0;
    const events = pending;
    pending = [];
    const latest = new Map<string, ItemEvent[]>();
    for (const e of events) latest.set(e.path, [...(latest.get(e.path) ?? []), e]);
    set((state) => ({
      items: state.items.map((item) => {
        const updates = latest.get(item.path);
        if (!updates || !isActive(item)) return item;
        let next = item;
        for (const e of updates) {
          switch (e.state) {
            case "running":
              next = { ...next, status: "converting", stage: e.stage, progress: e.progress, paused: false, batchId: e.batchId };
              break;
            case "paused":
              next = { ...next, paused: true };
              break;
            case "done":
              next = {
                ...next,
                status: e.report.output ? "done" : "skipped",
                report: e.report,
                progress: 1,
                paused: false,
                stage: undefined,
              };
              return next;
            case "failed":
              return { ...next, status: "failed", error: e.error, progress: undefined, paused: false, stage: undefined };
            case "cancelled":
              return { ...next, status: "cancelled", progress: undefined, paused: false, stage: undefined };
          }
        }
        return next;
      }),
    }));
  };

  const startRun = async (targets: QueueItem[]) => {
    if (targets.length === 0) return;
    const ids = new Set(targets.map((t) => t.id));
    const fresh = get().batchIds.length === 0;
    const settingsNow = get().settings;
    set((state) => ({
      items: state.items.map((item) =>
        ids.has(item.id)
          ? {
              ...item,
              status: "queued",
              progress: 0,
              stage: undefined,
              report: undefined,
              error: undefined,
              inRun: true,
              convertedWith: runKey(settingsFor(settingsNow, item), item),
            }
          : fresh
            ? { ...item, inRun: false }
            : item,
      ),
    }));
    const { settings, output, paused } = get();
    try {
      // The people chosen in each photo; photos never looked at get their faces detected.
      const subjects: Record<string, Subject[]> = {};
      const edits: Record<string, { look: LookSettings | null; retouch: RetouchSettings | null; frame: FrameSettings | null }> = {};
      for (const t of get().items.filter((i) => ids.has(i.id))) {
        const chosen = chosenSubjects(t);
        if (chosen && settingsFor(settings, t).retouch) subjects[t.path] = chosen;
        const own = photoEdits(settings, t);
        if (own) edits[t.path] = own;
      }
      const batchId = await ipc.startBatch(
        targets.map((t) => t.path),
        settings,
        output,
        subjects,
        edits,
      );
      set((state) => ({
        batchIds: [...state.batchIds, batchId],
        items: state.items.map((item) => (ids.has(item.id) && isActive(item) ? { ...item, batchId } : item)),
      }));
      if (paused) void ipc.pauseBatch(batchId);
    } catch (error) {
      const uiError = toUiError(error);
      set((state) => ({
        items: state.items.map((item) =>
          ids.has(item.id) && isActive(item) ? { ...item, status: "failed", error: uiError, progress: undefined } : item,
        ),
      }));
    }
  };

  const cancelItems = (items: QueueItem[]) => {
    const byBatch = new Map<number, string[]>();
    for (const item of items) {
      if (isActive(item) && item.batchId !== undefined) {
        byBatch.set(item.batchId, [...(byBatch.get(item.batchId) ?? []), item.path]);
      }
    }
    for (const [batchId, paths] of byBatch) void ipc.cancelBatch(batchId, paths);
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
      retouch: null,
      look: null,
      upscale: null,
      maxEdge: null,
      frame: null,
    },
    upscaler: null,
    output: { dir: null, template: "{name}", conflict: "rename" },
    batchIds: [],
    paused: false,
    history: [],
    compare: false,
    paletteOpen: false,
    customPresets: loadCustomPresets(),
    notice: null,
    aboutOpen: false,
    autoUpdateCheck: readUpdatePrefs().auto,
    update: { checking: false, checkedAt: readUpdatePrefs().checkedAt },

    setAboutOpen: (aboutOpen) => set({ aboutOpen }),

    setAutoUpdateCheck: (auto) => {
      set({ autoUpdateCheck: auto });
      writeUpdatePrefs({ ...readUpdatePrefs(), auto });
    },

    checkForUpdate: async (quiet = false) => {
      if (get().update.checking) return;
      set((state) => ({ update: { ...state.update, checking: true, error: undefined } }));
      try {
        const info = await ipc.checkForUpdate();
        const checkedAt = Date.now();
        writeUpdatePrefs({ ...readUpdatePrefs(), checkedAt });
        set({ update: { checking: false, info, checkedAt } });
        if (info.newer)
          get().notify(`Pictotoy ${info.latest} is available.`, { label: "Download", run: () => void openUrl(info.url) });
        else if (!quiet) get().notify("Pictotoy is up to date.");
      } catch (error) {
        const message = toUiError(error).message;
        set((state) => ({ update: { ...state.update, checking: false, error: message } }));
        if (!quiet) get().notify(message);
      }
    },

    setCompare: (compare) =>
      set((state) => ({ compare: typeof compare === "function" ? compare(state.compare) : compare })),

    setPaletteOpen: (paletteOpen) => set({ paletteOpen }),

    notify: (message, action) => {
      const id = Date.now();
      set({ notice: { id, message, action } });
      setTimeout(
        () => {
          if (get().notice?.id === id) set({ notice: null });
        },
        action ? 12000 : 5000,
      );
    },

    applySettings: (settings) => {
      // Presets are about the file; the framing stays.
      set((state) => ({ settings: { ...settings, frame: state.settings.frame } }));
      void replan();
    },

    savePreset: (name) => {
      const { presets, id } = saveCustomPreset(name, get().settings);
      set({ customPresets: presets });
      return id;
    },

    deletePreset: (id) => set({ customPresets: deleteCustomPreset(id) }),

    paste: async () => {
      try {
        const paths = await ipc.pasteClipboard();
        if (paths.length === 0) {
          get().notify("The clipboard has no picture or image files to add.");
          return;
        }
        await get().addPaths(paths);
      } catch (error) {
        get().notify(toUiError(error).message);
      }
    },

    init: () => {
      void ipc.listFormats().then((formats) => set({ formats }));
      // Only with the user's consent, and at most once a day.
      const { auto, checkedAt } = readUpdatePrefs();
      if (auto && Date.now() - (checkedAt ?? 0) > UPDATE_INTERVAL) void get().checkForUpdate(true);
      void ipc
        .upscalerStatus()
        .then((upscaler) => set({ upscaler }))
        .catch(() => set({ upscaler: { installed: false, available: false, gpus: [], reason: "The AI upscaler couldn't be checked." } }));
      const subscriptions = [
        ipc.onBatchItem((event) => {
          pending.push(event);
          if (!frame) frame = requestAnimationFrame(flush);
        }),
        ipc.onBatchFinished((summary) => {
          if (frame) {
            cancelAnimationFrame(frame);
            flush();
          }
          set((state) => {
            const batchIds = state.batchIds.filter((id) => id !== summary.batchId);
            return { batchIds, paused: batchIds.length === 0 ? false : state.paused };
          });
        }),
      ];
      return () => subscriptions.forEach((s) => void s.then((unlisten) => unlisten()));
    },

    addPaths: async (paths) => {
      const expanded = await ipc.expandPaths(paths);
      const known = new Set(get().items.map((item) => item.path));
      const additions: QueueItem[] = expanded
        .filter((path) => !known.has(path))
        .map((path) => ({ id: crypto.randomUUID(), path, name: basename(path), status: "inspecting", warnings: [] }));
      if (additions.length === 0) return;
      remember();
      set((state) => ({ items: [...state.items, ...additions], selectedId: state.selectedId ?? additions[0].id }));

      // Inspect a few at a time so a large folder doesn't flood the decoder threads.
      const queue = [...additions];
      const worker = async () => {
        for (let item = queue.shift(); item; item = queue.shift()) {
          if (!get().items.some((queued) => queued.id === item.id)) continue; // removed (or undone) meanwhile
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

    setEdit: (patch) => {
      // Framing redraws the same view, so there's no new preview to time.
      if (Object.keys(patch).some((k) => k !== "frame")) perf.editStarted();
      const { items, selectedId } = get();
      const selected = items.find((i) => i.id === selectedId);
      const ownPatch: OwnEdits = {};
      const defaults: Partial<ConvertSettings> = {};
      for (const key of Object.keys(patch) as EditKey[]) {
        if (hasOwn(selected, key)) ownPatch[key] = patch[key] as never;
        else defaults[key] = patch[key] as never;
      }
      if (Object.keys(ownPatch).length > 0) {
        set((state) => ({
          items: state.items.map((i) => (i.id === selectedId ? { ...i, own: { ...i.own, ...ownPatch } } : i)),
        }));
      }
      if (Object.keys(defaults).length > 0) set((state) => ({ settings: { ...state.settings, ...defaults } }));
      clearTimeout(replanTimer);
      replanTimer = setTimeout(() => void replan(), 120);
    },

    setOwnFrame: (id, frame) => {
      set((state) => ({ items: state.items.map((i) => (i.id === id ? { ...i, own: { ...i.own, frame } } : i)) }));
      clearTimeout(replanTimer);
      replanTimer = setTimeout(() => void replan(), 120);
    },

    restoreFrame: (id, own, fallback) => {
      set((state) => ({
        settings: { ...state.settings, frame: fallback },
        items: state.items.map((i) => {
          if (i.id !== id) return i;
          const next: OwnEdits = { ...i.own };
          if (own === undefined) delete next.frame;
          else next.frame = own;
          return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
        }),
      }));
      void replan();
    },

    setOwn: (id, key, own) => {
      remember();
      set((state) => ({
        items: state.items.map((i) => {
          if (i.id !== id) return i;
          const next: OwnEdits = { ...i.own };
          if (own) next[key] = state.settings[key] as never;
          else delete next[key];
          return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
        }),
      }));
      void replan();
    },

    useForAll: (id, key) => {
      const item = get().items.find((i) => i.id === id);
      if (!item || !hasOwn(item, key)) return;
      remember();
      const mine = item.own![key];
      set((state) => ({
        settings: { ...state.settings, [key]: mine },
        items: state.items.map((i) => {
          if (i.id !== id) return i;
          const next: OwnEdits = { ...i.own };
          delete next[key];
          return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
        }),
      }));
      void replan();
    },

    detectFaces: async (id) => {
      const item = get().items.find((i) => i.id === id);
      if (!item || item.people || item.detecting || !item.inspection) return;
      const patch = (p: Partial<QueueItem>) =>
        set((state) => ({ items: state.items.map((i) => (i.id === id ? { ...i, ...p } : i)) }));
      patch({ detecting: true });
      try {
        // Numbered left to right, as people read a group photo.
        const faces = (await ipc.detectFaces(item.path)).sort((a, b) => a.x + a.width / 2 - (b.x + b.width / 2));
        const drawn = get().items.find((i) => i.id === id)?.people ?? [];
        patch({ detecting: false, people: [...faces.map((subject) => ({ subject, on: true })), ...drawn] });
      } catch {
        patch({ detecting: false, people: get().items.find((i) => i.id === id)?.people ?? [] });
      }
    },

    choosePerson: (id, index, on) => {
      perf.editStarted();
      set((state) => ({
        items: state.items.map((i) =>
          i.id === id && i.people ? { ...i, people: i.people.map((p, n) => (index === null || n === index ? { ...p, on } : p)) } : i,
        ),
      }));
    },

    addPerson: (id, subject) =>
      set((state) => ({
        items: state.items.map((i) => (i.id === id ? { ...i, people: [...(i.people ?? []), { subject, on: true, drawn: true }] } : i)),
      })),

    removePerson: (id, index) =>
      set((state) => ({
        items: state.items.map((i) => (i.id === id && i.people ? { ...i, people: i.people.filter((_, n) => n !== index) } : i)),
      })),

    removeItem: (id) => {
      const item = get().items.find((queued) => queued.id === id);
      if (!item) return;
      cancelItems([item]);
      remember();
      set((state) => {
        const index = state.items.findIndex((queued) => queued.id === id);
        const items = state.items.filter((queued) => queued.id !== id);
        const next = items[Math.min(index, items.length - 1)];
        return { items, selectedId: state.selectedId === id ? (next?.id ?? null) : state.selectedId };
      });
    },

    clearQueue: () => {
      if (get().items.length === 0) return;
      cancelItems(get().items);
      remember();
      set({ items: [], selectedId: null });
    },

    selectItem: (selectedId) => {
      if (selectedId !== get().selectedId) perf.switchStarted();
      set({ selectedId });
    },

    selectAdjacent: (delta) => {
      const { items, selectedId } = get();
      if (items.length === 0) return;
      const index = items.findIndex((item) => item.id === selectedId);
      const next = index < 0 ? 0 : Math.max(0, Math.min(items.length - 1, index + delta));
      if (items[next].id !== selectedId) perf.switchStarted();
      set({ selectedId: items[next].id });
    },

    beginReorder: remember,

    reorder: (items) => set({ items }),

    moveSelected: (delta) => {
      const { items, selectedId } = get();
      const index = items.findIndex((item) => item.id === selectedId);
      const target = index + delta;
      if (index < 0 || target < 0 || target >= items.length) return;
      remember();
      const next = [...items];
      [next[index], next[target]] = [next[target], next[index]];
      set({ items: next });
    },

    undo: () => {
      const { history, items: current } = get();
      const snapshot = history[history.length - 1];
      if (!snapshot) return;
      // Items still in the queue keep their live state; restored ones that were converting when
      // removed were cancelled then.
      const live = new Map(current.map((item) => [item.id, item]));
      const items = snapshot.items.map(
        (item) =>
          live.get(item.id) ??
          (isActive(item) ? { ...item, status: "cancelled" as const, progress: undefined, stage: undefined } : item),
      );
      set({
        items,
        history: history.slice(0, -1),
        selectedId: items.some((item) => item.id === snapshot.selectedId) ? snapshot.selectedId : (items[0]?.id ?? null),
      });
      void replan();
    },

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
      // Sliders change settings on every step: plan once they settle.
      clearTimeout(replanTimer);
      replanTimer = setTimeout(() => void replan(), 120);
    },

    updateOutput: (patch) => set((state) => ({ output: { ...state.output, ...patch } })),

    convert: (again = false) => {
      const running = get().batchIds.length > 0;
      return startRun(get().items.filter((i) => (again ? isRunnable(i) : isPending(i)) && !(running && i.inRun)));
    },

    retry: (ids) => startRun(get().items.filter((item) => ids.includes(item.id) && isRunnable(item))),

    pause: () => {
      set({ paused: true });
      for (const id of get().batchIds) void ipc.pauseBatch(id);
    },

    resume: () => {
      set({ paused: false });
      for (const id of get().batchIds) void ipc.resumeBatch(id);
    },

    cancelAll: () => {
      for (const id of get().batchIds) void ipc.cancelBatch(id);
    },
  };
});
