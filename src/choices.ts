// Choices Pictotoy remembers between runs, in this computer's local storage: the output settings
// (format, quality, metadata, size, where files go) and how the window is laid out. The photos
// and their edits are the session (session.ts), restored only when the user says so.
import type { ConvertSettings, OutputSettings } from "./ipc";

const KEY = "pictotoy.choices.v1";

export type Layout = {
  /** The queue shrunk to a rail of buttons. */
  queueCollapsed: boolean;
  /** The inspector's width in pixels. */
  inspectorWidth: number;
  /** "More options" open on the Convert tab. */
  moreOptions: boolean;
  /** A goal card was picked once: the Convert tab then opens with the goal as one line. */
  goalPicked: boolean;
};

/** The edits are per session; everything else about the output is a remembered choice. */
export type OutputChoice = Omit<ConvertSettings, "look" | "retouch" | "frame">;

export type Choices = {
  settings?: Partial<OutputChoice>;
  output?: Partial<OutputSettings>;
  layout?: Partial<Layout>;
  /** The edit kinds last pasted. */
  pasteKinds?: string[];
  /** The tip over the sample photo was closed. */
  sampleTipSeen?: boolean;
  /** The folder watched last. */
  watchFolder?: string;
};

export const INSPECTOR_WIDTH = { min: 264, max: 480, initial: 296 } as const;

export const clampInspector = (width: number) =>
  Math.round(Math.min(INSPECTOR_WIDTH.max, Math.max(INSPECTOR_WIDTH.min, Number.isFinite(width) ? width : INSPECTOR_WIDTH.initial)));

export function readChoices(): Choices {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return parsed && typeof parsed === "object" ? (parsed as Choices) : {};
  } catch {
    return {};
  }
}

/** Merge `patch` into the remembered choices. */
export function rememberChoices(patch: Choices) {
  try {
    const current = readChoices();
    const next: Choices = {
      ...current,
      ...patch,
      settings: patch.settings ? { ...current.settings, ...patch.settings } : current.settings,
      output: patch.output ? { ...current.output, ...patch.output } : current.output,
      layout: patch.layout ? { ...current.layout, ...patch.layout } : current.layout,
    };
    localStorage.setItem(KEY, JSON.stringify(next));
  } catch {
    // Storage full or unavailable: the choice just isn't remembered.
  }
}

export function layoutChoice(): Layout {
  const l = readChoices().layout ?? {};
  return {
    queueCollapsed: l.queueCollapsed === true,
    inspectorWidth: clampInspector(l.inspectorWidth ?? INSPECTOR_WIDTH.initial),
    moreOptions: l.moreOptions === true,
    goalPicked: l.goalPicked === true,
  };
}

/** The output part of `settings`, to remember. */
export function outputChoice(settings: ConvertSettings): OutputChoice {
  const { look: _look, retouch: _retouch, frame: _frame, ...rest } = settings;
  return rest;
}

/** Remembered output settings laid over `base`, keeping only fields of the right type. */
export function withRemembered<T extends object>(base: T, saved: Partial<T> | undefined): T {
  if (!saved || typeof saved !== "object") return base;
  const out = { ...base };
  for (const key of Object.keys(base) as (keyof T)[]) {
    const value = saved[key];
    if (value === undefined) continue;
    const want = base[key];
    const same = want === null || value === null ? true : Array.isArray(want) ? Array.isArray(value) : typeof want === typeof value;
    if (same) out[key] = value as T[keyof T];
  }
  return out;
}
