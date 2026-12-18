/**
 * Timings for the performance targets, shown in the performance overlay (Ctrl+Alt+P).
 *
 * Every timing is measured from the user's action to pixels on screen:
 * - edit: a look or retouch change → the first complete draw of the new view.
 * - settle: the last change of a burst (a slider released) → the last view it produced is
 *   complete (retouch's full-resolution pass included).
 * - switch: selecting another photo → the first pixels of it.
 * - lookGrid: a photo's look tiles requested → ready.
 * - frame: the gap between animation frames while the overlay is open; long ones are counted,
 *   separately while a batch runs.
 *
 * Nothing leaves the app: samples live in memory and are cleared on restart.
 */

export type Metric = "edit" | "settle" | "switch" | "lookGrid" | "frame" | "batchFrame";

/** Target in milliseconds, compared with the median (frames: with the maximum). */
export const TARGETS: Record<Metric, number> = {
  edit: 16,
  settle: 300,
  switch: 50,
  lookGrid: 500,
  frame: 50,
  batchFrame: 50,
};

export const LABELS: Record<Metric, string> = {
  edit: "Edit → preview",
  settle: "Release → settled",
  switch: "Switch photo",
  lookGrid: "Look tiles ready",
  frame: "Frame gap",
  batchFrame: "Frame gap in batch",
};

export type Summary = { n: number; last: number; median: number; p95: number; max: number };

/** The value at fraction `q` (0–1) of sorted samples, by the nearest-rank method. */
export function quantile(sorted: number[], q: number): number {
  if (sorted.length === 0) return NaN;
  const rank = Math.ceil(q * sorted.length);
  return sorted[Math.min(sorted.length - 1, Math.max(0, rank - 1))];
}

export function summarize(samples: readonly number[]): Summary | null {
  if (samples.length === 0) return null;
  const sorted = [...samples].sort((a, b) => a - b);
  return {
    n: samples.length,
    last: samples[samples.length - 1],
    median: quantile(sorted, 0.5),
    p95: quantile(sorted, 0.95),
    max: sorted[sorted.length - 1],
  };
}

/** Whether a summary meets its target: frames by their worst gap, the rest by the median. */
export function meets(metric: Metric, s: Summary): boolean {
  const value = metric === "frame" || metric === "batchFrame" ? s.max : s.median;
  return value <= TARGETS[metric];
}

const KEEP = 200;
/** An edit or switch that never shows (a change that gives the same picture) is dropped. */
const GIVE_UP_MS = 5000;
/** Quiet time after the last change before a burst counts as settled. */
const SETTLE_QUIET_MS = 1000;

/** What the viewer shows: a view, or a view through a GPU grade. */
export type Picture = number | string;

type Pending = { t: number; view: Picture | null };

export class PerfRecorder {
  /** The latest samples per metric, for the median and p95. */
  private samples = new Map<Metric, number[]>();
  /** Every sample since the last clear: count, worst and over-target, so a long batch's worst frame isn't forgotten. */
  private totals = new Map<Metric, { n: number; max: number; over: number }>();
  private listeners = new Set<() => void>();
  private now: () => number;

  /** The view drawn last, complete or not. */
  private shown: Picture | null = null;
  private edit: Pending | null = null;
  private switching: Pending | null = null;
  private burst: { lastEdit: number; view: Picture | null; done: number | null; timer: ReturnType<typeof setTimeout> | null } | null = null;

  batchRunning = false;

  constructor(now: () => number = () => performance.now()) {
    this.now = now;
  }

  record(metric: Metric, ms: number) {
    const list = this.samples.get(metric) ?? [];
    list.push(ms);
    if (list.length > KEEP) list.shift();
    this.samples.set(metric, list);
    const total = this.totals.get(metric) ?? { n: 0, max: 0, over: 0 };
    total.n++;
    total.max = Math.max(total.max, ms);
    if (ms > TARGETS[metric]) total.over++;
    this.totals.set(metric, total);
    this.listeners.forEach((l) => l());
  }

  /** Median and p95 of the latest samples; count and max of all since the last clear. */
  summary(metric: Metric): Summary | null {
    const s = summarize(this.samples.get(metric) ?? []);
    const total = this.totals.get(metric);
    return s && total ? { ...s, n: total.n, max: total.max } : s;
  }

  /** Samples over the target since the last clear. */
  over(metric: Metric): number {
    return this.totals.get(metric)?.over ?? 0;
  }

  clear() {
    this.samples.clear();
    this.totals.clear();
    this.listeners.forEach((l) => l());
  }

  subscribe(listener: () => void) {
    this.listeners.add(listener);
    return () => void this.listeners.delete(listener);
  }

  /** A look or retouch setting changed. */
  editStarted() {
    const t = this.now();
    if (!this.edit || t - this.edit.t > GIVE_UP_MS) this.edit = { t, view: this.shown };
    if (this.burst?.timer) clearTimeout(this.burst.timer);
    this.burst = { lastEdit: t, view: this.shown, done: null, timer: null };
    this.armSettle();
  }

  /** Another photo was selected. */
  switchStarted() {
    this.switching = { t: this.now(), view: this.shown };
    // A switch ends any edit in flight: its view will never be drawn.
    this.edit = null;
    if (this.burst?.timer) clearTimeout(this.burst.timer);
    this.burst = null;
  }

  /** The viewer drew `view`: `complete` when every tile on screen was sharp, `any` when some pixels showed. */
  viewDrawn(view: Picture, complete: boolean, any: boolean) {
    const t = this.now();
    this.shown = view;
    if (this.switching) {
      if (t - this.switching.t > GIVE_UP_MS) this.switching = null;
      else if (any && view !== this.switching.view) {
        this.record("switch", t - this.switching.t);
        this.switching = null;
      }
    }
    if (!complete) return;
    if (this.edit) {
      if (t - this.edit.t > GIVE_UP_MS) this.edit = null;
      else if (view !== this.edit.view) {
        this.record("edit", t - this.edit.t);
        this.edit = null;
      }
    }
    // Each new complete view moves the end of the burst on: the last one (retouch's
    // full-resolution pass, say) is when the picture settled.
    if (this.burst && view !== this.burst.view) {
      this.burst.done = t;
      this.burst.view = view;
      this.armSettle();
    }
  }

  private armSettle() {
    const burst = this.burst;
    if (!burst) return;
    if (burst.timer) clearTimeout(burst.timer);
    burst.timer = setTimeout(() => {
      if (this.burst !== burst) return;
      if (burst.done !== null) this.record("settle", burst.done - burst.lastEdit);
      this.burst = null;
    }, SETTLE_QUIET_MS);
  }

  /** Time a promise-like piece of work from now. */
  start(metric: Metric) {
    const t = this.now();
    return () => this.record(metric, this.now() - t);
  }

  frame(ms: number) {
    this.record(this.batchRunning ? "batchFrame" : "frame", ms);
  }
}

export const perf = new PerfRecorder();
