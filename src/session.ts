// The last session, kept in the app data folder so the queue comes back on reopen: the photos,
// each one's own crop, look and retouch, and the defaults they follow. Face detections are not
// kept: faces are found again, and the user's choices (who is left out, faces drawn by hand)
// are put back on them.
import type { ConvertSettings, FrameSettings, LookSettings, RetouchSettings, Subject } from "./ipc";
import type { OwnEdits, Person, QueueItem } from "./store";

export const SESSION_VERSION = 1;

type Box = { x: number; y: number; width: number; height: number };

/** A choice about one face: left out (a detected face), or drawn by hand. */
export type SavedPerson = Box & { on: boolean; drawn?: boolean };

export type SavedItem = { path: string; own?: OwnEdits; people?: SavedPerson[] };

export type Session = {
  version: number;
  savedAt: number;
  /** The look, retouch and framing every photo without its own follows. */
  edits: { look: LookSettings | null; retouch: RetouchSettings | null; frame: FrameSettings | null };
  selectedPath: string | null;
  items: SavedItem[];
};

const box = (s: Box): Box => ({ x: s.x, y: s.y, width: s.width, height: s.height });

/** The choices worth keeping about a photo's people: detected faces left out, and drawn ones. */
export function peopleChoices(people: Person[] | undefined): SavedPerson[] | undefined {
  const kept = (people ?? []).filter((p) => p.drawn || !p.on).map((p) => ({ ...box(p.subject), on: p.on, ...(p.drawn ? { drawn: true } : {}) }));
  return kept.length > 0 ? kept : undefined;
}

export function sessionOf(state: { items: QueueItem[]; settings: ConvertSettings; selectedId: string | null }, now = Date.now()): Session {
  const selected = state.items.find((i) => i.id === state.selectedId);
  return {
    version: SESSION_VERSION,
    savedAt: now,
    edits: { look: state.settings.look, retouch: state.settings.retouch, frame: state.settings.frame },
    selectedPath: selected?.path ?? null,
    items: state.items.map((i) => {
      // Faces not detected yet: the choices waiting to be put back still count.
      const people = i.people ? peopleChoices(i.people) : i.peopleHint;
      return { path: i.path, ...(i.own ? { own: i.own } : {}), ...(people ? { people } : {}) };
    }),
  };
}

const isBox = (b: unknown): b is Box =>
  !!b && typeof b === "object" && ["x", "y", "width", "height"].every((k) => Number.isFinite((b as Record<string, unknown>)[k]));

/** A saved session read back, or null when it is missing, empty, damaged or from a newer version. */
export function parseSession(json: string | null | undefined): Session | null {
  if (!json) return null;
  try {
    const s = JSON.parse(json) as Partial<Session>;
    if (s?.version !== SESSION_VERSION || !Array.isArray(s.items)) return null;
    const items = s.items
      .filter((i): i is SavedItem => typeof i?.path === "string" && i.path.length > 0)
      .map((i) => ({
        path: i.path,
        ...(i.own && typeof i.own === "object" ? { own: i.own } : {}),
        ...(Array.isArray(i.people) ? { people: i.people.filter(isBox).map((p) => ({ ...box(p), on: p.on === true, ...(p.drawn ? { drawn: true } : {}) })) } : {}),
      }));
    if (items.length === 0) return null;
    const e = (s.edits ?? {}) as Partial<Session["edits"]>;
    return {
      version: SESSION_VERSION,
      savedAt: typeof s.savedAt === "number" ? s.savedAt : 0,
      edits: { look: e.look ?? null, retouch: e.retouch ?? null, frame: e.frame ?? null },
      selectedPath: typeof s.selectedPath === "string" ? s.selectedPath : null,
      items,
    };
  } catch {
    return null;
  }
}

/** How much of `a` and `b` overlap, as intersection over union (0–1). */
export function overlap(a: Box, b: Box) {
  const w = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
  const h = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
  if (w <= 0 || h <= 0) return 0;
  const inter = w * h;
  return inter / (a.width * a.height + b.width * b.height - inter);
}

/** Faces this close to a saved one are the same face found again. */
export const SAME_FACE = 0.4;

/**
 * The people in a photo after its faces were detected again: each detected face left out before
 * is left out again (matched by position), and faces drawn by hand come back as they were.
 */
export function reapplyPeople(faces: Subject[], saved: SavedPerson[]): Person[] {
  const leftOut = saved.filter((p) => !p.drawn && !p.on);
  const used = new Set<number>();
  const detected = faces.map((subject) => {
    let best = -1;
    let bestScore = SAME_FACE;
    leftOut.forEach((p, n) => {
      const score = overlap(subject, p);
      if (!used.has(n) && score >= bestScore) [best, bestScore] = [n, score];
    });
    if (best >= 0) used.add(best);
    return { subject, on: best < 0 };
  });
  const drawn = saved.filter((p) => p.drawn).map((p) => ({ subject: box(p), on: p.on, drawn: true }));
  return [...detected, ...drawn];
}
