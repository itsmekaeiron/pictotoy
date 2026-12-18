// One app-wide history: every edit, scope change, settings change and queue change, as labeled
// entries ("Crop · IMG_0412.jpg"). An entry keeps the state before and after its change; undo
// replays after → before onto the current state, touching only what that change touched, so
// later work on other photos (or live conversion progress) is never rolled back.
import type { ConvertSettings } from "./ipc";
import type { QueueItem } from "./store";

export type Snap = { items: QueueItem[]; settings: ConvertSettings; selectedId: string | null };

export type Entry = {
  id: number;
  /** What changed: "Crop", "Look", "Remove". */
  label: string;
  /** The photo it changed, selected again when it's undone; null for every photo or the queue. */
  photoId: string | null;
  /** The photo's name at the time, or "all photos". */
  photoName: string | null;
  before: Snap;
  after: Snap;
  /** Last change folded into this entry. */
  time: number;
  /** Changes with the same key in quick succession (a slider drag) are one entry. */
  mergeKey?: string;
};

export const HISTORY_LIMIT = 100;
/** Steps of one gesture (slider, nudges) closer than this are one entry. */
export const MERGE_MS = 1000;

export function entryTitle(e: Pick<Entry, "label" | "photoName">) {
  return e.photoName ? `${e.label} · ${e.photoName}` : e.label;
}

const order = (s: Snap) => s.items.map((i) => i.id).join("\n");

function settingsChanged(a: ConvertSettings, b: ConvertSettings) {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]) as Set<keyof ConvertSettings>;
  for (const k of keys) if (JSON.stringify(a[k]) !== JSON.stringify(b[k])) return true;
  return false;
}

/** Whether anything history keeps differs between two states. */
export function changed(a: Snap, b: Snap) {
  if (order(a) !== order(b) || settingsChanged(a.settings, b.settings)) return true;
  const bs = new Map(b.items.map((i) => [i.id, i]));
  return a.items.some((i) => {
    const j = bs.get(i.id);
    return !!j && (i.own !== j.own || i.people !== j.people);
  });
}

/**
 * The change \`from\` → \`to\` made again on \`current\`: the settings that differ, each photo's own
 * edits and people, and the queue's makeup and order. Photos added since keep their place at the
 * end; photos brought back come from \`to\` through \`revive\`. Returns what it removed, so running
 * conversions of those can be cancelled.
 */
export function replay(current: Snap, from: Snap, to: Snap, revive: (item: QueueItem) => QueueItem) {
  let items = current.items;
  let removed: QueueItem[] = [];
  if (order(from) !== order(to)) {
    const live = new Map(current.items.map((i) => [i.id, i]));
    const inFrom = new Set(from.items.map((i) => i.id));
    const inTo = new Set(to.items.map((i) => i.id));
    const ordered = to.items.map((i) => live.get(i.id) ?? revive(i));
    const added = current.items.filter((i) => !inFrom.has(i.id) && !inTo.has(i.id));
    removed = current.items.filter((i) => inFrom.has(i.id) && !inTo.has(i.id));
    items = [...ordered, ...added];
  }
  const a = new Map(from.items.map((i) => [i.id, i]));
  const b = new Map(to.items.map((i) => [i.id, i]));
  items = items.map((i) => {
    const ai = a.get(i.id);
    const bi = b.get(i.id);
    if (!ai || !bi) return i;
    let next = i;
    if (ai.own !== bi.own) next = { ...next, own: bi.own };
    if (ai.people !== bi.people) next = { ...next, people: bi.people };
    return next;
  });
  let settings = current.settings;
  const keys = new Set([...Object.keys(from.settings), ...Object.keys(to.settings)]) as Set<keyof ConvertSettings>;
  for (const k of keys) {
    if (JSON.stringify(from.settings[k]) !== JSON.stringify(to.settings[k])) settings = { ...settings, [k]: to.settings[k] };
  }
  return { items, settings, removed };
}

/** The history after a change: a new entry, or the last one extended when it's the same gesture. */
export function record(past: Entry[], entry: Omit<Entry, "id">, nextId: number): Entry[] {
  const top = past[past.length - 1];
  if (entry.mergeKey && top?.mergeKey === entry.mergeKey && entry.time - top.time < MERGE_MS) {
    return [...past.slice(0, -1), { ...top, after: entry.after, time: entry.time }];
  }
  return [...past.slice(-(HISTORY_LIMIT - 1)), { ...entry, id: nextId }];
}
