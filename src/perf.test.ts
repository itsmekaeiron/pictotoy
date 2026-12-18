import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PerfRecorder, meets, quantile, summarize } from "./perf";

describe("quantile and summarize", () => {
  it("uses the nearest rank", () => {
    const sorted = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    expect(quantile(sorted, 0.5)).toBe(5);
    expect(quantile(sorted, 0.95)).toBe(10);
    expect(quantile(sorted, 0)).toBe(1);
    expect(quantile([], 0.5)).toBeNaN();
  });

  it("summarizes unsorted samples", () => {
    expect(summarize([30, 10, 20])).toEqual({ n: 3, last: 20, median: 20, p95: 30, max: 30 });
    expect(summarize([])).toBeNull();
  });

  it("judges frames by their worst gap and the rest by the median", () => {
    const s = { n: 3, last: 10, median: 10, p95: 60, max: 60 };
    expect(meets("edit", s)).toBe(true);
    expect(meets("frame", s)).toBe(false);
  });
});

describe("PerfRecorder", () => {
  let t = 0;
  let perf: PerfRecorder;
  beforeEach(() => {
    vi.useFakeTimers();
    t = 0;
    perf = new PerfRecorder(() => t);
    perf.viewDrawn(1, true, true); // the photo as it was
  });
  afterEach(() => vi.useRealTimers());

  it("times an edit to the first complete draw of a new view", () => {
    t = 100;
    perf.editStarted();
    t = 105;
    perf.viewDrawn(1, true, true); // the old view redrawn: not the edit yet
    t = 110;
    perf.viewDrawn(2, false, true); // new view, tiles still loading
    t = 130;
    perf.viewDrawn(2, true, true);
    expect(perf.summary("edit")?.last).toBe(30);
  });

  it("measures a slider drag from its oldest change still waiting", () => {
    t = 0;
    perf.editStarted();
    t = 10;
    perf.editStarted();
    t = 40;
    perf.viewDrawn(3, true, true);
    expect(perf.summary("edit")?.last).toBe(40);
  });

  it("settles on the last view after the last change, once things go quiet", () => {
    t = 0;
    perf.editStarted();
    t = 20;
    perf.viewDrawn(2, true, true); // quick retouch preview
    t = 250;
    perf.viewDrawn(3, true, true); // full-resolution pass
    expect(perf.summary("settle")).toBeNull();
    vi.advanceTimersByTime(1000);
    expect(perf.summary("settle")?.last).toBe(250);
  });

  it("times a photo switch to its first pixels", () => {
    t = 0;
    perf.switchStarted();
    t = 5;
    perf.viewDrawn(1, true, true); // still the old photo
    t = 12;
    perf.viewDrawn(7, false, false); // new photo, nothing loaded
    t = 40;
    perf.viewDrawn(7, false, true);
    expect(perf.summary("switch")?.last).toBe(40);
  });

  it("drops an edit that never changes the picture", () => {
    t = 0;
    perf.editStarted();
    t = 6000;
    perf.viewDrawn(2, true, true);
    expect(perf.summary("edit")).toBeNull();
  });

  it("keeps the worst frame of a long run", () => {
    perf.frame(80);
    for (let i = 0; i < 500; i++) perf.frame(16);
    const s = perf.summary("frame")!;
    expect(s.max).toBe(80);
    expect(s.n).toBe(501);
    expect(perf.over("frame")).toBe(1);
  });

  it("files frames during a batch separately", () => {
    perf.batchRunning = true;
    perf.frame(60);
    expect(perf.summary("batchFrame")?.max).toBe(60);
    expect(perf.summary("frame")).toBeNull();
  });
});

describe("PerfRecorder with GPU grades", () => {
  it("counts a new grade of the same view as a new picture", () => {
    vi.useFakeTimers();
    let t = 0;
    const perf = new PerfRecorder(() => t);
    perf.viewDrawn("7|momiji|0.5", true, true);
    t = 10;
    perf.editStarted();
    t = 14;
    perf.viewDrawn("7|momiji|0.6", true, true); // only the strength uniform changed
    expect(perf.summary("edit")?.last).toBe(4);
    vi.useRealTimers();
  });
});
