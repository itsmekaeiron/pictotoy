// Several photos at once: which are selected (Shift/Ctrl-click, Ctrl+A), and copying one photo's
// edits onto others. Pure functions over queue items, so the store and its tests share them.
import { turnedSize, type FrameSettings } from "./frame";
import type { ConvertSettings } from "./ipc";

/** What the selection needs of a queue item. */
type Item = { id: string; inspection?: { info: { width: number; height: number } } };
/** What it needs of the store. */
type State<T extends Item> = { items: T[]; selectedId: string | null; selectedIds: string[] };

/**
 * The selected photos, in queue order. The selected photo (the one shown) is always one of them;
 * when code elsewhere selects a photo outside the set, the selection is just that photo.
 */
export function selectionOf<T extends Item>(s: State<T>): T[] {
  if (!s.selectedId) return [];
  if (!s.selectedIds.includes(s.selectedId)) return s.items.filter((i) => i.id === s.selectedId);
  const ids = new Set(s.selectedIds);
  return s.items.filter((i) => ids.has(i.id));
}

/** How many photos are selected (a number, so components can subscribe to it). */
export const selectionCount = <T extends Item>(s: State<T>) => (s.selectedId && s.selectedIds.includes(s.selectedId) ? selectionOf(s).length : s.selectedId ? 1 : 0);

/** Whether `id` is in the selection, without building it. */
export const isSelected = <T extends Item>(s: State<T>, id: string) =>
  s.selectedId === id || (!!s.selectedId && s.selectedIds.includes(s.selectedId) && s.selectedIds.includes(id));

/** The photos from `anchor` to `id` in queue order, both included (Shift-click). */
export function rangeIds(items: Item[], anchor: string | null, id: string): string[] {
  const a = items.findIndex((i) => i.id === anchor);
  const b = items.findIndex((i) => i.id === id);
  if (b < 0) return [];
  if (a < 0) return [id];
  const [lo, hi] = a < b ? [a, b] : [b, a];
  return items.slice(lo, hi + 1).map((i) => i.id);
}

/**
 * Ctrl-click: `id` joins or leaves the selection. Returns the new set and the photo to show: the
 * one clicked when it joins; when it leaves and was shown, the nearest one still selected.
 */
export function toggleIn(items: Item[], selected: string[], shown: string | null, id: string) {
  const has = selected.includes(id);
  if (!has) return { ids: [...selected, id], shown: id };
  const ids = selected.filter((s) => s !== id);
  if (ids.length === 0) return { ids: [id], shown: id }; // the last one stays selected
  if (shown !== id) return { ids, shown };
  const at = items.findIndex((i) => i.id === id);
  const order = items.map((i, n) => ({ id: i.id, d: Math.abs(n - at) })).filter((x) => ids.includes(x.id));
  order.sort((x, y) => x.d - y.d);
  return { ids, shown: order[0]?.id ?? ids[0] };
}

/** A whole-number ratio close to w : h, small where one is close (3:2 rather than 6000:4000). */
export function ratioOf(w: number, h: number): [number, number] {
  const r = w / h;
  for (let d = 1; d <= 32; d++) {
    const n = Math.round(r * d);
    if (n > 0 && Math.abs(n / d - r) / r < 0.005) return [n, d];
  }
  const a = Math.max(1, Math.round(w));
  const b = Math.max(1, Math.round(h));
  const gcd = (x: number, y: number): number => (y ? gcd(y, x % y) : x);
  const g = gcd(a, b);
  return [a / g, b / g];
}

/**
 * One photo's framing for another photo. Turns, mirroring and straightening carry over as they
 * are; a crop placed by hand doesn't fit another picture, so its shape is kept and it's placed
 * again (centered, or on the faces with the faces anchor, which are found in each photo).
 */
export function frameFor(frame: FrameSettings | null, source?: { width: number; height: number }): FrameSettings | null {
  if (!frame || !frame.crop) return frame;
  let aspect = frame.aspect;
  if (!aspect && source) {
    const [tw, th] = turnedSize(frame, source.width, source.height);
    aspect = ratioOf(frame.crop.w * tw, frame.crop.h * th);
  }
  const { free: _free, ...rest } = frame;
  return { ...rest, crop: null, aspect };
}

export type EditKind = "look" | "retouch" | "frame";
export const EDIT_KINDS: EditKind[] = ["look", "retouch", "frame"];

/** Edits copied from a photo (Ctrl+Shift+C), to paste on others (Ctrl+Shift+V). */
export type CopiedEdits = {
  fromId: string;
  fromName: string;
  /** The source's size, for placing a hand-made crop again on other photos. */
  size?: { width: number; height: number };
  edits: Pick<ConvertSettings, EditKind>;
};

/**
 * The own edits each target gets from a paste of `kinds`: the copied values, the framing made to
 * fit each photo (the source itself keeps its crop as it is).
 */
export function pastedEdits(copied: CopiedEdits, kinds: EditKind[], targetId: string) {
  const out: Partial<Pick<ConvertSettings, EditKind>> = {};
  for (const k of kinds) {
    if (k === "frame") out.frame = targetId === copied.fromId ? copied.edits.frame : frameFor(copied.edits.frame, copied.size);
    else out[k] = copied.edits[k] as never;
  }
  return out;
}
