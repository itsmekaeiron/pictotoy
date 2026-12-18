import { describe, expect, it } from "vitest";
import { QUEUE_OVERSCAN, QUEUE_WINDOW_MIN, queueWindow, revealTop } from "./queueWindow";

describe("the queue's window", () => {
  it("renders a short queue whole", () => {
    expect(queueWindow(QUEUE_WINDOW_MIN, 0, 600, 60)).toBeNull();
  });

  it("renders the rows on screen and a few more, padding the rest", () => {
    // 500 rows of 60 px, scrolled to row 100, 600 px tall: rows 100–110 show.
    const w = queueWindow(500, 6000, 600, 60)!;
    expect(w.start).toBe(100 - QUEUE_OVERSCAN);
    expect(w.end).toBe(110 + QUEUE_OVERSCAN);
    expect(w.padTop + (w.end - w.start) * 60 + w.padBottom).toBe(500 * 60);
  });

  it("stays inside the queue at both ends", () => {
    expect(queueWindow(500, 0, 600, 60)).toMatchObject({ start: 0, padTop: 0 });
    const last = queueWindow(500, 500 * 60 - 600, 600, 60)!;
    expect(last.end).toBe(500);
    expect(last.padBottom).toBe(0);
    // Overscrolled (rubber-band) or the queue just shrank.
    expect(queueWindow(100, 99999, 600, 60)).toMatchObject({ start: 100, end: 100, padBottom: 0 });
  });

  it("scrolls just enough to show a row", () => {
    expect(revealTop(5, 600, 600, 60)).toBe(300); // above: to its top
    expect(revealTop(30, 0, 600, 60)).toBe(31 * 60 - 600); // below: to its bottom
    expect(revealTop(12, 600, 600, 60)).toBe(600); // already shown
  });
});
