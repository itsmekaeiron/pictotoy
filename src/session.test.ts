import { describe, expect, it } from "vitest";
import { overlap, parseSession, peopleChoices, reapplyPeople, sessionOf, SESSION_VERSION } from "./session";
import type { ConvertSettings } from "./ipc";
import type { QueueItem } from "./store";

const settings = { format: "png", look: { id: "sakura", strength: 80, recipe: null }, retouch: null, frame: null } as unknown as ConvertSettings;
const face = (x: number, score = 0.9) => ({ x, y: 10, width: 40, height: 40, landmarks: [[1, 2]] as [number, number][], score });
const item = (path: string, extra: Partial<QueueItem> = {}): QueueItem => ({ id: path, path, name: path, status: "ready", warnings: [], ...extra });

describe("the saved session", () => {
  it("keeps the photos in order, their own edits, the defaults and the shown photo", () => {
    const frame = { quarter: 1, flipH: false, flipV: false, angle: 0, aspect: null, crop: null, anchor: "center" } as const;
    const s = sessionOf({ items: [item("C:/b.jpg", { own: { frame } }), item("C:/a.jpg")], settings, selectedId: "C:/a.jpg" }, 5);
    expect(s).toEqual({
      version: SESSION_VERSION,
      savedAt: 5,
      edits: { look: settings.look, retouch: null, frame: null },
      selectedPath: "C:/a.jpg",
      items: [{ path: "C:/b.jpg", own: { frame } }, { path: "C:/a.jpg" }],
    });
    expect(parseSession(JSON.stringify(s))).toEqual(s);
  });

  it("keeps no face detections, only the choices about them", () => {
    const people = [
      { subject: face(0), on: true },
      { subject: face(100), on: false },
      { subject: { x: 200, y: 5, width: 30, height: 30 }, on: true, drawn: true },
    ];
    const saved = peopleChoices(people)!;
    expect(saved).toEqual([
      { x: 100, y: 10, width: 40, height: 40, on: false },
      { x: 200, y: 5, width: 30, height: 30, on: true, drawn: true },
    ]);
    // No landmarks or scores: nothing the detector found is kept beyond where a choice was made.
    expect(JSON.stringify(saved)).not.toMatch(/landmarks|score/);
    expect(peopleChoices([{ subject: face(0), on: true }])).toBeUndefined();
    // Choices still waiting for their faces are saved again as they are.
    const hinted = sessionOf({ items: [item("C:/a.jpg", { peopleHint: saved })], settings, selectedId: null });
    expect(hinted.items[0].people).toEqual(saved);
  });

  it("puts the choices back on the faces found again", () => {
    const saved = [
      { x: 102, y: 12, width: 40, height: 40, on: false },
      { x: 300, y: 5, width: 30, height: 30, on: true, drawn: true },
    ];
    const people = reapplyPeople([face(0), face(100), face(180)], saved);
    expect(people.map((p) => p.on)).toEqual([true, false, true, true]);
    expect(people[3]).toEqual({ subject: { x: 300, y: 5, width: 30, height: 30 }, on: true, drawn: true });
    // A face that moved away (a different photo now at that path) is retouched again.
    expect(reapplyPeople([face(400)], saved).map((p) => p.on)).toEqual([true, true]);
    // One saved choice covers one face only.
    expect(reapplyPeople([face(100), face(101)], saved.slice(0, 1)).filter((p) => !p.on)).toHaveLength(1);
  });

  it("measures overlap as intersection over union", () => {
    const a = { x: 0, y: 0, width: 10, height: 10 };
    expect(overlap(a, a)).toBe(1);
    expect(overlap(a, { x: 5, y: 0, width: 10, height: 10 })).toBeCloseTo(50 / 150);
    expect(overlap(a, { x: 20, y: 0, width: 10, height: 10 })).toBe(0);
  });

  it("ignores a missing, empty, damaged or newer session", () => {
    expect(parseSession(null)).toBeNull();
    expect(parseSession("{not json")).toBeNull();
    expect(parseSession(JSON.stringify({ version: SESSION_VERSION, items: [] }))).toBeNull();
    expect(parseSession(JSON.stringify({ version: SESSION_VERSION + 1, items: [{ path: "C:/a.jpg" }] }))).toBeNull();
    const s = parseSession(JSON.stringify({ version: SESSION_VERSION, items: [{ path: "" }, { path: "C:/a.jpg", people: [{ x: "1" }, { x: 1, y: 2, width: 3, height: 4, on: false }] }] }));
    expect(s?.items).toEqual([{ path: "C:/a.jpg", people: [{ x: 1, y: 2, width: 3, height: 4, on: false }] }]);
    expect(s?.edits).toEqual({ look: null, retouch: null, frame: null });
  });
});
