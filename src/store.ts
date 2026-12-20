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
import { changed, entryTitle, record, replay, type Entry, type Snap } from "./history";
import { deleteCustomPreset, loadCustomPresets, saveCustomPreset, type Preset } from "./presets";
import { applyGoal, GOALS, type GoalId } from "./goals";
import { outputChoice, readChoices, rememberChoices, withRemembered } from "./choices";
import { parseSession, reapplyPeople, sessionOf, type SavedPerson, type Session } from "./session";
import { frameFor, pastedEdits, rangeIds, selectionOf, toggleIn, type CopiedEdits, type EditKind } from "./selection";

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
  /** With no faces: the centre of what stands out (source pixels), for the crop to follow; null if nothing does. */
  focus?: [number, number] | null;
  /** This photo's own look, retouch and/or frame, in place of the defaults (a key that's absent follows them). */
  own?: OwnEdits;
  /** Choices about this photo's people from the last session, put back once its faces are found again. */
  peopleHint?: SavedPerson[];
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

/** Whether a photo has anything "Reset this photo" would undo: its own edits, or people chosen by hand. */
export const hasPhotoEdits = (item: QueueItem | null | undefined) =>
  !!item && (!!item.own || !!item.peopleHint || !!item.people?.some((p) => p.drawn || !p.on));

/** The people to retouch in an item, or null when its faces aren't known yet (they're then detected). */
export function chosenSubjects(item: QueueItem): Subject[] | null {
  return item.people ? item.people.filter((p) => p.on).map((p) => p.subject) : null;
}

/** What a conversion of `item` with `settings` depends on, as a comparable string. */
export function runKey(settings: ConvertSettings, item: QueueItem) {
  const subjects = settings.retouch ? chosenSubjects(item) : null;
  return JSON.stringify(subjects ? { ...settings, subjects } : settings);
}

type AddOptions = {
  /** The history label (default "Add …"). */
  label?: string;
  /** The paths are queue entries already (a session): kept in order, not expanded. */
  exact?: boolean;
  /** More fields for the new item at `path` (its own edits, say). */
  extra?: (path: string) => Partial<QueueItem>;
};

type WorkspaceStore = {
  formats: FormatEntry[];
  items: QueueItem[];
  /** The photo shown and edited. */
  selectedId: string | null;
  /** Photos selected together with it (Shift/Ctrl-click, Ctrl+A); see `selectionOf`. */
  selectedIds: string[];
  /** Where a Shift-click range starts. */
  anchorId: string | null;
  /** Edits copied from a photo, to paste on others. */
  copied: CopiedEdits | null;
  /** The paste dialog (choose which edits) is open. */
  pasteOpen: boolean;
  settings: ConvertSettings;
  /** Whether AI upscaling can run (null until the GPU probe answers). */
  upscaler: UpscalerStatus | null;
  output: OutputSettings;
  /** Batches still running in Rust. */
  batchIds: number[];
  paused: boolean;
  /** Undo history, oldest first; `future` holds what was undone, for redo (newest last). */
  past: Entry[];
  future: Entry[];
  /** Compare view on (the canvas shows original | result). */
  compare: boolean;
  paletteOpen: boolean;
  customPresets: Preset[];
  /** The last session, offered back until the user restores it or starts fresh. */
  restore: Session | null;
  /** Bring back the last session's photos and edits. */
  restoreSession: () => Promise<void>;
  /** Forget the last session. */
  startFresh: () => void;
  /** The last run's photos all finished: when, and how long it took (for the Totoy's wobble). */
  finished: { at: number; ms: number; count: number } | null;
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
  /** Pick a goal card: its output settings; the edits stay. */
  pickGoal: (id: GoalId) => void;
  deletePreset: (id: string) => void;
  /** Queue what the clipboard holds: copied files, or a copied picture. */
  paste: () => Promise<void>;
  init: () => () => void;
  addPaths: (paths: string[], options?: AddOptions) => Promise<void>;
  removeItem: (id: string) => void;
  clearQueue: () => void;
  /** Select one photo (a plain click). */
  selectItem: (id: string | null) => void;
  /** Ctrl-click: add a photo to the selection, or take it out. */
  toggleSelect: (id: string) => void;
  /** Shift-click: select from the last clicked photo to this one. */
  selectRange: (id: string) => void;
  selectAll: () => void;
  /** Back to the shown photo alone. */
  clearSelection: () => void;
  /** Remove several photos as one change. */
  removeItems: (ids: string[]) => void;
  /** "Reset" for several photos as one change. */
  resetPhotos: (ids: string[]) => void;
  /** Copy a photo's look, retouch and framing (the shown photo's by default). */
  copyEdits: (id?: string) => void;
  setPasteOpen: (open: boolean) => void;
  /** Give the selected photos the copied edits of these kinds, as their own. */
  pasteEdits: (kinds: EditKind[]) => void;
  selectAdjacent: (delta: number) => void;
  /** Kept for callers; a drag's steps are one history entry anyway. */
  beginReorder: () => void;
  reorder: (items: QueueItem[]) => void;
  moveSelected: (delta: number) => void;
  /** Undo the last change, anywhere; a change to another photo selects it. */
  undo: () => void;
  redo: () => void;
  /** Drop a photo's own look, retouch and framing, and retouch everyone in it again. */
  resetPhoto: (id: string) => void;
  setFormat: (format: FormatId) => void;
  updateSettings: (patch: Partial<ConvertSettings>) => void;
  updateOutput: (patch: Partial<OutputSettings>) => void;
  /** Change the look, retouch or frame: the selected photo's own if it has one, otherwise the default. */
  setEdit: (patch: Partial<Pick<ConvertSettings, "look" | "retouch" | "frame">>, label?: string) => void;
  /** Give one photo this frame as its own (placing a crop by hand is always about one photo). */
  setOwnFrame: (id: string, frame: FrameSettings | null, label?: string) => void;
  /** Put a photo's framing back as it was (`own` undefined: it follows the default again). */
  restoreFrame: (id: string, own: FrameSettings | null | undefined, fallback: FrameSettings | null) => void;
  /**
   * Give a photo its own look or retouch (starting from the default), or return it to the default.
   * With several photos selected, it's all of them, and they start from the shown photo's.
   */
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
/** How long the session waits for changes to settle before it is saved. */
const SESSION_SAVE_DELAY_MS = 1000;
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
export const useWorkspaceStore = create<WorkspaceStore>((set, get) => {
  // Inspection results for a big folder arrive hundreds at a time: apply them once per frame,
  // so the queue renders once per frame rather than once per file.
  let patches = new Map<string, Partial<QueueItem>>();
  let patchFrame: ReturnType<typeof setTimeout> | number = 0;
  // Outside a browser (tests) a timer stands in for the frame.
  const raf = typeof requestAnimationFrame === "function";
  const flushPatches = () => {
    if (patchFrame) (raf ? cancelAnimationFrame(patchFrame as number) : clearTimeout(patchFrame));
    patchFrame = 0;
    if (patches.size === 0) return;
    const batch = patches;
    patches = new Map();
    set((state) => ({ items: state.items.map((item) => (batch.has(item.id) ? { ...item, ...batch.get(item.id) } : item)) }));
  };
  const patchItem = (id: string, patch: Partial<QueueItem>) => {
    patches.set(id, { ...patches.get(id), ...patch });
    if (!patchFrame) patchFrame = raf ? requestAnimationFrame(flushPatches) : setTimeout(flushPatches, 16);
  };

  // ---- history ----
  let entryId = 0;
  const snap = (): Snap => {
    const s = get();
    return { items: s.items, settings: s.settings, selectedId: s.selectedId };
  };
  /**
   * Make a change and file it in the history. `photo` is the photo it's about ("all" for the
   * defaults every photo follows, null for the queue as a whole). Steps sharing `merge` in quick
   * succession (a slider drag) become one entry.
   */
  const change = (label: string, photo: QueueItem | "all" | null | undefined, mutate: () => void, merge?: string) => {
    const before = snap();
    mutate();
    const after = snap();
    if (!changed(before, after)) return;
    const photoId = photo && photo !== "all" ? photo.id : null;
    const photoName = photo === "all" ? "all photos" : photo ? photo.name : null;
    set((state) => ({
      past: record(state.past, { label, photoId, photoName, before, after, time: Date.now(), mergeKey: merge && `${merge}|${photoId}` }, ++entryId),
      future: [],
    }));
  };
  /** The photos an edit of the shown photo applies to, and what history calls them. */
  const editTargets = () => {
    const s = get();
    const sel = selectionOf(s);
    const primary = sel.find((i) => i.id === s.selectedId);
    const scope = primary && sel.length > 1 ? { ...primary, name: `${sel.length} photos` } : primary;
    return { sel, primary, scope };
  };
  /** The shown photo's edit, made right for another selected photo: a crop is placed again. */
  const forPhoto = <K extends EditKey>(key: K, value: OwnEdits[K], primary: QueueItem | undefined, target: QueueItem): OwnEdits[K] =>
    key === "frame" && primary && target.id !== primary.id ? (frameFor(value as FrameSettings | null, primary.inspection?.info) as OwnEdits[K]) : value;
  const withoutOwn = (i: QueueItem, key: EditKey): QueueItem => {
    const next: OwnEdits = { ...i.own };
    delete next[key];
    return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
  };
  const revive = (item: QueueItem): QueueItem =>
    isActive(item) ? { ...item, status: "cancelled", progress: undefined, stage: undefined } : item;
  const step = (undo: boolean) => {
    const { past, future } = get();
    const entry = undo ? past[past.length - 1] : future[future.length - 1];
    if (!entry) return;
    const [from, to] = undo ? [entry.after, entry.before] : [entry.before, entry.after];
    const { items, settings, removed } = replay(snap(), from, to, revive);
    cancelItems(removed);
    const has = (id: string | null) => !!id && items.some((i) => i.id === id);
    const current = get().selectedId;
    const selectedId = has(entry.photoId) ? entry.photoId : has(current) ? current : has(to.selectedId) ? to.selectedId : (items[0]?.id ?? null);
    if (selectedId !== current) perf.switchStarted();
    set({
      items,
      settings,
      selectedId,
      past: undo ? past.slice(0, -1) : [...past, entry],
      future: undo ? [...future, entry] : future.slice(0, -1),
    });
    void replan();
    get().notify(`${undo ? "Undid" : "Redid"} ${entryTitle(entry)}`, {
      label: undo ? "Redo" : "Undo",
      run: () => (undo ? get().redo() : get().undo()),
    });
  };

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
                status: e.report.output || e.report.variants?.some((v) => v.output) ? "done" : "skipped",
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

  let runStarted = 0;
  const startRun = async (targets: QueueItem[]) => {
    if (targets.length === 0) return;
    const ids = new Set(targets.map((t) => t.id));
    const fresh = get().batchIds.length === 0;
    if (fresh) runStarted = Date.now();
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
    // Photos whose people choices came from the last session: find their faces first, so the
    // people left out stay left out.
    const settingsBefore = get().settings;
    const hinted = get().items.filter((i) => ids.has(i.id) && i.peopleHint && !i.people && settingsFor(settingsBefore, i).retouch);
    await Promise.all(hinted.map((i) => get().detectFaces(i.id)));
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

  /** A photo without its own edits, everyone in it retouched again and drawn faces gone. */
  const resetOne = (i: QueueItem): QueueItem => ({
    ...i,
    own: undefined,
    peopleHint: undefined,
    people: i.people?.some((p) => p.drawn || !p.on) ? i.people.filter((p) => !p.drawn).map((p) => ({ ...p, on: true })) : i.people,
  });
  const cancelItems = (items: QueueItem[]) => {
    const byBatch = new Map<number, string[]>();
    for (const item of items) {
      if (isActive(item) && item.batchId !== undefined) {
        byBatch.set(item.batchId, [...(byBatch.get(item.batchId) ?? []), item.path]);
      }
    }
    for (const [batchId, paths] of byBatch) void ipc.cancelBatch(batchId, paths);
  };

  const remembered = readChoices();
  return {
    formats: [],
    items: [],
    selectedId: null,
    selectedIds: [],
    anchorId: null,
    copied: null,
    pasteOpen: false,
    settings: {
      ...withRemembered(
        {
          format: "png",
          lossless: true,
          quality: 100,
          keepMetadata: true,
          stripGps: true,
          background: [255, 255, 255],
          verify: true,
          upscale: null,
          maxEdge: null,
          variants: [],
        } as ReturnType<typeof outputChoice>,
        remembered.settings,
      ),
      retouch: null,
      look: null,
      frame: null,
    },
    upscaler: null,
    output: withRemembered<OutputSettings>({ dir: null, template: "{name}", conflict: "rename" }, remembered.output),
    restore: null,
    finished: null,
    batchIds: [],
    paused: false,
    past: [],
    future: [],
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
      // Presets are about the main file; the framing and the other versions stay (unless the
      // preset has versions of its own).
      change("Preset", null, () =>
        set((state) => ({
          settings: { ...settings, frame: state.settings.frame, variants: settings.variants?.length ? settings.variants : state.settings.variants },
        })),
      );
      void replan();
    },

    pickGoal: (id) => {
      const goal = GOALS.find((g) => g.id === id);
      const next = goal && applyGoal(goal, get().settings, get().formats);
      if (!goal || !next) return;
      change(`Goal: ${goal.title}`, null, () => set({ settings: next }));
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
      void ipc.listFormats().then((formats) => {
        set({ formats });
        // A remembered format this build can't write goes back to the default.
        if (!formats.some((f) => f.id === get().settings.format && f.write)) {
          const png = formats.find((f) => f.id === "png");
          if (png) set((state) => ({ settings: { ...state.settings, format: "png", lossless: png.defaultLossless, quality: png.defaultQuality } }));
        }
      });
      // Offer the last session back; nothing is saved over it until the user decides.
      let saving = false;
      let saveAgain = false;
      let saveTimer: ReturnType<typeof setTimeout> | undefined;
      let decided = false;
      const save = async () => {
        if (saving) {
          saveAgain = true;
          return;
        }
        saving = true;
        try {
          const s = get();
          if (s.items.length === 0) await ipc.clearSession();
          else await ipc.saveSession(JSON.stringify(sessionOf(s)));
        } catch {
          // Not saved this time; the next change tries again.
        } finally {
          saving = false;
          if (saveAgain) {
            saveAgain = false;
            void save();
          }
        }
      };
      const scheduleSave = () => {
        clearTimeout(saveTimer);
        saveTimer = setTimeout(() => void save(), SESSION_SAVE_DELAY_MS);
      };
      void ipc
        .loadSession()
        .then((json) => {
          const session = parseSession(json);
          if (session && get().items.length === 0) set({ restore: session });
          else decided = true;
        })
        .catch(() => {
          decided = true;
        });
      const unsubscribe = useWorkspaceStore.subscribe((state, prev) => {
        if (state.settings !== prev.settings) rememberChoices({ settings: outputChoice(state.settings) });
        if (state.output !== prev.output) rememberChoices({ output: state.output });
        if (prev.restore && !state.restore) decided = true;
        // Photos added instead of restoring: they are the session now.
        if (state.restore && state.items.length > 0 && prev.items.length === 0) {
          useWorkspaceStore.setState({ restore: null });
          return;
        }
        if (decided && (state.items !== prev.items || state.settings !== prev.settings || state.selectedId !== prev.selectedId)) scheduleSave();
      });
      // Closing the window: save what's pending now.
      const flushSave = () => {
        if (!decided || !saveTimer) return;
        clearTimeout(saveTimer);
        saveTimer = undefined;
        void save();
      };
      window.addEventListener("beforeunload", flushSave);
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
            const over = batchIds.length === 0 && state.batchIds.length > 0;
            const count = over ? state.items.filter((i) => i.inRun && i.status === "done").length : 0;
            return {
              batchIds,
              paused: batchIds.length === 0 ? false : state.paused,
              finished: over && count > 0 ? { at: Date.now(), ms: Date.now() - runStarted, count } : state.finished,
            };
          });
        }),
      ];
      return () => {
        subscriptions.forEach((s) => void s.then((unlisten) => unlisten()));
        unsubscribe();
        window.removeEventListener("beforeunload", flushSave);
        clearTimeout(saveTimer);
      };
    },

    addPaths: async (paths, options = {}) => {
      const expanded = options.exact ? paths : await ipc.expandPaths(paths);
      const known = new Set(get().items.map((item) => item.path));
      const additions: QueueItem[] = expanded
        .filter((path) => !known.has(path))
        .map((path) => ({ id: crypto.randomUUID(), path, name: basename(path), status: "inspecting", warnings: [], ...options.extra?.(path) }));
      if (additions.length === 0) return;
      const label = options.label ?? (additions.length === 1 ? "Add" : `Add ${additions.length} photos`);
      change(label, additions.length === 1 ? additions[0] : null, () =>
        set((state) => ({ items: [...state.items, ...additions], selectedId: state.selectedId ?? additions[0].id })),
      );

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
      flushPatches();
      await replan();
    },

    setEdit: (patch, label) => {
      // Framing redraws the same view, so there's no new preview to time.
      if (Object.keys(patch).some((k) => k !== "frame")) perf.editStarted();
      // The shown photo's own edit goes to every selected photo; otherwise the default changes.
      const { sel, primary: selected, scope } = editTargets();
      const ownPatch: OwnEdits = {};
      const defaults: Partial<ConvertSettings> = {};
      const keys = Object.keys(patch) as EditKey[];
      for (const key of keys) {
        if (hasOwn(selected, key)) ownPatch[key] = patch[key] as never;
        else defaults[key] = patch[key] as never;
      }
      const name = label ?? ({ look: "Look", retouch: "Retouch", frame: "Frame" } as const)[keys[0]];
      const own = Object.keys(ownPatch).length > 0;
      const targets = new Set(sel.map((i) => i.id));
      change(
        name,
        own ? scope : "all",
        () => {
          if (own) {
            set((state) => ({
              items: state.items.map((i) => {
                if (!targets.has(i.id)) return i;
                const mine: OwnEdits = {};
                for (const k of Object.keys(ownPatch) as EditKey[]) mine[k] = forPhoto(k, ownPatch[k], selected, i) as never;
                return { ...i, own: { ...i.own, ...mine } };
              }),
            }));
          }
          if (Object.keys(defaults).length > 0) set((state) => ({ settings: { ...state.settings, ...defaults } }));
        },
        `edit:${name}`,
      );
      clearTimeout(replanTimer);
      replanTimer = setTimeout(() => void replan(), 120);
    },

    setOwnFrame: (id, frame, label = "Crop") => {
      change(
        label,
        get().items.find((i) => i.id === id),
        () => set((state) => ({ items: state.items.map((i) => (i.id === id ? { ...i, own: { ...i.own, frame } } : i)) })),
        `frame:${label}`,
      );
      clearTimeout(replanTimer);
      replanTimer = setTimeout(() => void replan(), 120);
    },

    restoreFrame: (id, own, fallback) => {
      change("Cancel framing", get().items.find((i) => i.id === id), () =>
        set((state) => ({
          settings: { ...state.settings, frame: fallback },
          items: state.items.map((i) => {
            if (i.id !== id) return i;
            const next: OwnEdits = { ...i.own };
            if (own === undefined) delete next.frame;
            else next.frame = own;
            return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
          }),
        })),
      );
      void replan();
    },

    setOwn: (id, key, own) => {
      const noun = { look: "look", retouch: "retouch", frame: "framing" }[key];
      const t = editTargets();
      // Several selected (the shown photo among them): all of them, starting from what it shows.
      const many = t.sel.length > 1 && t.primary?.id === id;
      const photo = many ? t.primary! : get().items.find((i) => i.id === id);
      if (!photo) return;
      const targets = new Set(many ? t.sel.map((i) => i.id) : [id]);
      const start = settingsFor(get().settings, photo)[key];
      change(own ? `Own ${noun}` : `Shared ${noun}`, many ? t.scope : photo, () =>
        set((state) => ({
          items: state.items.map((i) => {
            if (!targets.has(i.id)) return i;
            if (!own) return withoutOwn(i, key);
            return { ...i, own: { ...i.own, [key]: forPhoto(key, start as never, photo, i) } };
          }),
        })),
      );
      void replan();
    },

    useForAll: (id, key) => {
      const item = get().items.find((i) => i.id === id);
      if (!item || !hasOwn(item, key)) return;
      const mine = item.own![key];
      const noun = { look: "Look", retouch: "Retouch", frame: "Framing" }[key];
      change(`${noun} for all photos`, item, () =>
        set((state) => ({
          settings: { ...state.settings, [key]: mine },
          items: state.items.map((i) => {
            if (i.id !== id) return i;
            const next: OwnEdits = { ...i.own };
            delete next[key];
            return { ...i, own: Object.keys(next).length > 0 ? next : undefined };
          }),
        })),
      );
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
        const now = get().items.find((i) => i.id === id);
        const drawn = now?.people ?? [];
        const people = now?.peopleHint ? [...reapplyPeople(faces, now.peopleHint), ...drawn] : [...faces.map((subject) => ({ subject, on: true })), ...drawn];
        // No one in it: what the crop follows instead (as the conversion does).
        const focus = faces.length === 0 ? await ipc.findFocus(item.path).catch(() => null) : null;
        patch({ detecting: false, people, focus, peopleHint: undefined });
      } catch {
        const now = get().items.find((i) => i.id === id);
        const drawn = now?.peopleHint ? reapplyPeople([], now.peopleHint) : [];
        patch({ detecting: false, people: [...drawn, ...(now?.people ?? [])], peopleHint: undefined });
      }
    },

    choosePerson: (id, index, on) => {
      perf.editStarted();
      const label = index === null ? (on ? "Retouch everyone" : "Retouch no one") : on ? `Retouch person ${index + 1}` : `Leave out person ${index + 1}`;
      change(label, get().items.find((i) => i.id === id), () =>
        set((state) => ({
          items: state.items.map((i) =>
            i.id === id && i.people ? { ...i, people: i.people.map((p, n) => (index === null || n === index ? { ...p, on } : p)) } : i,
          ),
        })),
      );
    },

    addPerson: (id, subject) =>
      change("Add a face", get().items.find((i) => i.id === id), () =>
        set((state) => ({
          items: state.items.map((i) => (i.id === id ? { ...i, people: [...(i.people ?? []), { subject, on: true, drawn: true }] } : i)),
        })),
      ),

    removePerson: (id, index) =>
      change("Remove a face", get().items.find((i) => i.id === id), () =>
        set((state) => ({
          items: state.items.map((i) => (i.id === id && i.people ? { ...i, people: i.people.filter((_, n) => n !== index) } : i)),
        })),
      ),

    removeItem: (id) => {
      const item = get().items.find((queued) => queued.id === id);
      if (!item) return;
      cancelItems([item]);
      change("Remove", item, () =>
        set((state) => {
          const index = state.items.findIndex((queued) => queued.id === id);
          const items = state.items.filter((queued) => queued.id !== id);
          const next = items[Math.min(index, items.length - 1)];
          return { items, selectedId: state.selectedId === id ? (next?.id ?? null) : state.selectedId };
        }),
      );
    },

    clearQueue: () => {
      if (get().items.length === 0) return;
      cancelItems(get().items);
      change("Clear the queue", null, () => set({ items: [], selectedId: null }));
    },

    restoreSession: async () => {
      const session = get().restore;
      if (!session) return;
      set({ restore: null });
      const paths = session.items.map((i) => i.path);
      const there = await ipc.pathsExist(paths).catch(() => paths.map(() => true));
      const byPath = new Map(session.items.map((i) => [i.path, i]));
      const found = paths.filter((_, n) => there[n]);
      const missing = paths.length - found.length;
      if (found.length > 0) {
        set((state) => ({ settings: { ...state.settings, ...session.edits } }));
        await get().addPaths(found, {
          exact: true,
          label: "Restore the last session",
          extra: (path) => {
            const saved = byPath.get(path);
            return { ...(saved?.own ? { own: saved.own } : {}), ...(saved?.people?.length ? { peopleHint: saved.people } : {}) };
          },
        });
        const selected = get().items.find((i) => i.path === session.selectedPath);
        if (selected) get().selectItem(selected.id);
        // Photos whose people choices were kept: find their faces again now.
        for (const item of get().items) if (item.peopleHint && !item.people) void get().detectFaces(item.id);
      }
      const back = `${found.length} ${found.length === 1 ? "photo" : "photos"}`;
      get().notify(
        missing === 0
          ? `Restored ${back} with their edits.`
          : found.length === 0
            ? `The photos from last time are no longer there (moved, renamed or deleted).`
            : `Restored ${back}. ${missing} ${missing === 1 ? "is" : "are"} no longer there (moved, renamed or deleted).`,
      );
    },

    startFresh: () => {
      set({ restore: null });
      void Promise.resolve()
        .then(() => ipc.clearSession())
        .catch(() => {});
    },

    selectItem: (selectedId) => {
      if (selectedId !== get().selectedId) perf.switchStarted();
      set({ selectedId, selectedIds: selectedId ? [selectedId] : [], anchorId: selectedId });
    },

    toggleSelect: (id) => {
      const s = get();
      const current = selectionOf(s).map((i) => i.id);
      const next = toggleIn(s.items, current, s.selectedId, id);
      if (next.shown !== s.selectedId) perf.switchStarted();
      set({ selectedIds: next.ids, selectedId: next.shown, anchorId: id });
    },

    selectRange: (id) => {
      const s = get();
      const ids = rangeIds(s.items, s.anchorId ?? s.selectedId, id);
      if (ids.length === 0) return;
      if (id !== s.selectedId) perf.switchStarted();
      set({ selectedIds: ids, selectedId: id });
    },

    selectAll: () => {
      const s = get();
      if (s.items.length === 0) return;
      set({ selectedIds: s.items.map((i) => i.id), selectedId: s.selectedId ?? s.items[0].id });
    },

    clearSelection: () => {
      const { selectedId } = get();
      set({ selectedIds: selectedId ? [selectedId] : [], anchorId: selectedId });
    },

    removeItems: (ids) => {
      const gone = get().items.filter((i) => ids.includes(i.id));
      if (gone.length === 0) return;
      if (gone.length === 1) return get().removeItem(gone[0].id);
      cancelItems(gone);
      const drop = new Set(gone.map((i) => i.id));
      change(`Remove ${gone.length} photos`, null, () =>
        set((state) => {
          const first = state.items.findIndex((i) => drop.has(i.id));
          const items = state.items.filter((i) => !drop.has(i.id));
          const next = items[Math.min(first, items.length - 1)];
          const selectedId = state.selectedId && !drop.has(state.selectedId) ? state.selectedId : (next?.id ?? null);
          return { items, selectedId, selectedIds: selectedId ? [selectedId] : [], anchorId: selectedId };
        }),
      );
      void replan();
    },

    resetPhotos: (ids) => {
      const targets = get().items.filter((i) => ids.includes(i.id) && hasPhotoEdits(i));
      if (targets.length === 0) return;
      if (targets.length === 1) return get().resetPhoto(targets[0].id);
      perf.editStarted();
      const reset = new Set(targets.map((i) => i.id));
      const { primary } = editTargets();
      change("Reset", primary ? { ...primary, name: `${targets.length} photos` } : null, () =>
        set((state) => ({ items: state.items.map((i) => (reset.has(i.id) ? resetOne(i) : i)) })),
      );
      void replan();
    },

    copyEdits: (id) => {
      const s = get();
      const item = s.items.find((i) => i.id === (id ?? s.selectedId));
      if (!item) return;
      const e = settingsFor(s.settings, item);
      set({
        copied: { fromId: item.id, fromName: item.name, size: item.inspection?.info, edits: { look: e.look, retouch: e.retouch, frame: e.frame } },
      });
      get().notify(`Copied the edits of ${item.name}. Select other photos and press Ctrl+Shift+V.`);
    },

    setPasteOpen: (pasteOpen) => set({ pasteOpen: pasteOpen && !!get().copied }),

    pasteEdits: (kinds) => {
      const { copied } = get();
      if (!copied || kinds.length === 0) return;
      const { sel, primary } = editTargets();
      const targets = sel.filter((i) => i.id !== copied.fromId);
      if (targets.length === 0) return;
      perf.editStarted();
      const ids = new Set(targets.map((i) => i.id));
      const scope = targets.length === 1 ? targets[0] : primary ? { ...primary, name: `${targets.length} photos` } : null;
      change("Paste edits", scope, () =>
        set((state) => ({
          items: state.items.map((i) => (ids.has(i.id) ? { ...i, own: { ...i.own, ...pastedEdits(copied, kinds, i.id) } } : i)),
        })),
      );
      set({ pasteOpen: false });
      void replan();
    },

    selectAdjacent: (delta) => {
      const { items, selectedId } = get();
      if (items.length === 0) return;
      const index = items.findIndex((item) => item.id === selectedId);
      const next = index < 0 ? 0 : Math.max(0, Math.min(items.length - 1, index + delta));
      if (items[next].id !== selectedId) perf.switchStarted();
      set({ selectedId: items[next].id });
    },

    beginReorder: () => {},

    reorder: (items) => change("Reorder", null, () => set({ items }), "reorder"),

    moveSelected: (delta) => {
      const { items, selectedId } = get();
      const index = items.findIndex((item) => item.id === selectedId);
      const target = index + delta;
      if (index < 0 || target < 0 || target >= items.length) return;
      const next = [...items];
      [next[index], next[target]] = [next[target], next[index]];
      change("Move", items[index], () => set({ items: next }), "move");
    },

    undo: () => step(true),

    redo: () => step(false),

    resetPhoto: (id) => {
      const item = get().items.find((i) => i.id === id);
      if (!item) return;
      perf.editStarted();
      change("Reset", item, () => set((state) => ({ items: state.items.map((i) => (i.id === id ? resetOne(i) : i)) })));
      void replan();
    },

    setFormat: (format) => {
      const spec = get().formats.find((entry) => entry.id === format);
      if (!spec) return;
      // Switching format resets compression to that format's lossless-first defaults.
      change(`Format: ${spec.name}`, null, () =>
        set((state) => ({
          settings: { ...state.settings, format, lossless: spec.defaultLossless, quality: spec.defaultQuality },
        })),
      );
      void replan();
    },

    updateSettings: (patch) => {
      const key = Object.keys(patch)[0] as keyof ConvertSettings;
      const names: Partial<Record<keyof ConvertSettings, string>> = {
        lossless: "Compression",
        quality: "Quality",
        keepMetadata: "Metadata",
        stripGps: "GPS location",
        background: "Background",
        verify: "Verify",
        upscale: "Upscale",
        maxEdge: "Size",
        variants: "Versions",
      };
      const label = names[key] ?? "Settings";
      change(label, null, () => set((state) => ({ settings: { ...state.settings, ...patch } })), `setting:${label}`);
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
