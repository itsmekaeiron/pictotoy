import { describe, expect, it } from "vitest";
import {
  FrameCanvas,
  NO_FRAME,
  applyTo,
  canvasMatrix,
  cropMatrix,
  flipFrame,
  turnFrame,
  fills,
  frameLabel,
  innerSize,
  invert,
  padded,
  placementIsIdentity,
  isAxisAligned,
  isIdentity,
  multiply,
  resolve,
  wantsFaces,
  type FrameSettings,
} from "./frame";

const frame = (f: Partial<FrameSettings>): FrameSettings => ({ ...NO_FRAME, anchor: "center", ...f });
const face = (x: number, y: number, s: number) => ({ x, y, width: s, height: s });
const close = (a: number[], b: number[], eps = 1e-9) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i], -Math.log10(eps)));
/** The same frame, up to floating-point rounding of the crop. */
const round = (f: FrameSettings) => ({ ...f, crop: f.crop && { x: +f.crop.x.toFixed(9), y: +f.crop.y.toFixed(9), w: +f.crop.w.toFixed(9), h: +f.crop.h.toFixed(9) } });

// The same cases as src-tauri/src/frame.rs: both sides must place the crop identically.
describe("resolve (same answers as Rust)", () => {
  it("leaves an unframed photo whole", () => {
    expect(isIdentity(NO_FRAME)).toBe(true);
    const p = resolve(NO_FRAME, 5, 3);
    expect(p.rect).toEqual([0, 0, 5, 3]);
    expect(p.out).toEqual([5, 3]);
  });

  it("takes the largest centred crop of an aspect", () => {
    expect(resolve(frame({ aspect: [1, 1] }), 400, 300).rect).toEqual([50, 0, 300, 300]);
    const wide = resolve(frame({ aspect: [16, 9] }), 400, 300);
    expect(wide.out).toEqual([400, 225]);
    expect(wide.rect[1]).toBe(38);
  });

  it("turns: a quarter turn swaps the sides", () => {
    const p = resolve(frame({ quarter: 1 }), 3, 2);
    expect(p.turned).toEqual([2, 3]);
    expect(p.out).toEqual([2, 3]);
    expect(isIdentity(frame({ quarter: 4 }))).toBe(true);
  });

  it("never shows a corner when straightened, and the crop is the largest", () => {
    for (const angle of [-45, -12.5, -0.3, 3, 30, 45]) {
      for (const aspect of [null, [1, 1], [16, 9], [4, 5]] as const) {
        const p = resolve(frame({ angle, aspect: aspect as [number, number] | null }), 600, 400);
        const canvas = new FrameCanvas(600, 400, angle);
        expect(canvas.holds(p.rect)).toBe(true);
        const [x, y, w, h] = p.rect;
        expect(canvas.holds([x - w * 0.005, y - h * 0.005, w * 1.01, h * 1.01])).toBe(false);
      }
    }
  });

  it("follows the people with the faces anchor", () => {
    const f = frame({ aspect: [1, 1], anchor: "faces" });
    expect(resolve(f, 400, 300, [face(330, 100, 40)]).rect).toEqual([100, 0, 300, 300]);
    expect(resolve(f, 400, 300, [face(330, 100, 40)]).cutFaces).toBe(0);
    expect(resolve(f, 400, 300, [face(200, 100, 40)]).rect).toEqual([70, 0, 300, 300]);
    expect(resolve({ ...f, anchor: "center" }, 400, 300, [face(330, 100, 40)]).cutFaces).toBe(1);
    const turned = resolve({ ...f, quarter: 1 }, 400, 300, [face(330, 100, 40)]);
    expect(turned.turned).toEqual([300, 400]);
    expect(turned.rect).toEqual([0, 100, 300, 300]);
  });

  it("keeps a placed crop inside the photo", () => {
    expect(resolve(frame({ crop: { x: 0.25, y: 0.25, w: 0.5, h: 0.5 } }), 400, 300).rect).toEqual([100, 75, 200, 150]);
    expect(resolve(frame({ crop: { x: 0.8, y: 0, w: 0.5, h: 0.5 } }), 400, 300).rect).toEqual([200, 0, 200, 150]);
    const p = resolve(frame({ angle: 10, crop: { x: 0, y: 0, w: 1, h: 1 } }), 400, 300);
    expect(new FrameCanvas(400, 300, 10).holds(p.rect)).toBe(true);
    expect(p.rect[2] / p.rect[3]).toBeCloseTo(4 / 3, 9);
  });

  it("shrugs off bad numbers", () => {
    expect(resolve(frame({ angle: NaN, aspect: [0, 5] }), 10, 10).rect).toEqual([0, 0, 10, 10]);
    expect(resolve(frame({ angle: 400 }), 10, 10).angle).toBe(45);
    expect(resolve(frame({ crop: { x: 0.5, y: 0.5, w: 0, h: 0 } }), 10, 10).rect).toEqual([0, 0, 10, 10]);
  });

  it("asks for faces only when the automatic crop follows them", () => {
    expect(wantsFaces(NO_FRAME)).toBe(false);
    expect(wantsFaces({ ...NO_FRAME, aspect: [1, 1] })).toBe(true);
    expect(wantsFaces({ ...NO_FRAME, aspect: [1, 1], crop: { x: 0, y: 0, w: 1, h: 1 } })).toBe(false);
  });
});

describe("matrices", () => {
  it("map source corners where the pixels go", () => {
    // One clockwise turn of 3 × 2: the top-left corner goes to the top-right.
    const m = canvasMatrix(frame({ quarter: 1 }), 3, 2);
    close(applyTo(m, 0, 0), [2, 0]);
    close(applyTo(m, 3, 2), [0, 3]);
    expect(isAxisAligned(m)).toBe(true);
    // A half turn then a left–right mirror is a top–bottom flip.
    const a = canvasMatrix(frame({ quarter: 2, flipH: true }), 3, 2);
    const b = canvasMatrix(frame({ flipV: true }), 3, 2);
    close(a, b);
  });

  it("turn a point right of centre downward when straightening clockwise", () => {
    const m = canvasMatrix(frame({ angle: 30 }), 200, 200);
    const [x, y] = applyTo(m, 160, 100);
    expect(x).toBeCloseTo(100 + 60 * Math.cos(Math.PI / 6), 9);
    expect(y).toBeCloseTo(100 + 60 * Math.sin(Math.PI / 6), 9);
    expect(isAxisAligned(m)).toBe(false);
  });

  it("put the crop's corner at the origin and invert exactly", () => {
    const f = frame({ aspect: [1, 1] });
    const p = resolve(f, 400, 300);
    const m = cropMatrix(f, 400, 300, p);
    close(applyTo(m, 50, 0), [0, 0]);
    close(multiply(m, invert(m)), [1, 0, 0, 1, 0, 0]);
  });
});

describe("turning and flipping what's on screen", () => {
  // Where the crop's corners land on screen, as fractions of the result.
  const screenOf = (f: FrameSettings, w: number, h: number, sx: number, sy: number) => {
    const p = resolve(f, w, h);
    const [x, y] = applyTo(cropMatrix(f, w, h, p), sx, sy);
    return [x / p.out[0], y / p.out[1]];
  };

  it("turns the picture, its crop and the crop's shape together", () => {
    const f = frame({ crop: { x: 0.1, y: 0.2, w: 0.5, h: 0.4 }, flipH: true });
    const t = turnFrame(f);
    // The source point at the crop's top-left corner is now at its top-right corner.
    const before = screenOf(f, 400, 300, 400 - 0.1 * 400, 0.2 * 300);
    expect(before[0]).toBeCloseTo(0, 6);
    expect(before[1]).toBeCloseTo(0, 6);
    const after = screenOf(t, 400, 300, 400 - 0.1 * 400, 0.2 * 300);
    expect(after[0]).toBeCloseTo(1, 6);
    expect(after[1]).toBeCloseTo(0, 6);
    expect(resolve(t, 400, 300).out).toEqual([120, 200]);
    // Four turns either way come back.
    expect(round(turnFrame(turnFrame(turnFrame(turnFrame(f)))))).toEqual(round(f));
    expect(round(turnFrame(turnFrame(f), false))).toEqual(round(f));
    expect(turnFrame(frame({ aspect: [4, 5] })).aspect).toEqual([5, 4]);
  });

  it("mirrors the picture, its crop and its straightening", () => {
    const f = frame({ crop: { x: 0.1, y: 0.2, w: 0.5, h: 0.4 }, angle: 5 });
    const m = flipFrame(f, true);
    expect(m.angle).toBe(-5);
    expect(m.crop!.x).toBeCloseTo(0.4, 12);
    // A point on screen moves to the mirrored place.
    const p = resolve(f, 400, 300);
    const q = resolve(m, 400, 300);
    const [x0, y0] = applyTo(cropMatrix(f, 400, 300, p), 200, 150);
    const [x1, y1] = applyTo(cropMatrix(m, 400, 300, q), 200, 150);
    expect(x1).toBeCloseTo(p.rect[2] - x0, 6);
    expect(y1).toBeCloseTo(y0, 6);
    expect(round(flipFrame(flipFrame(f, false), false))).toEqual(round(f));
  });
});

describe("labels", () => {
  it("describes a frame in plain words", () => {
    expect(frameLabel(null)).toBe("the original framing");
    expect(frameLabel(frame({ aspect: [4, 5], quarter: 1 }))).toBe("a 4:5 crop, turned right");
    expect(frameLabel(frame({ angle: -2.5 }))).toBe("straightened 2.5°");
  });
});

// The same cases as the fill and focus tests in src-tauri/src/frame.rs.
describe("fills and the subject (same answers as Rust)", () => {
  const filled = (mode: "blur" | "mirror", aspect: [number, number]) => frame({ aspect, fill: { mode } });

  it("keeps the whole photo and pads to the shape", () => {
    const f = frame({ aspect: [1, 1], fill: { mode: "color", color: [10, 20, 30] } });
    expect(fills(f)).toBe(true);
    expect(wantsFaces({ ...f, anchor: "faces" })).toBe(false);
    let p = resolve(f, 400, 300);
    expect(p.rect).toEqual([0, 0, 400, 300]);
    expect([p.out, p.pad]).toEqual([
      [400, 400],
      [0, 50],
    ]);
    expect(innerSize(p)).toEqual([400, 300]);
    expect(placementIsIdentity(p)).toBe(false);
    p = resolve(filled("mirror", [16, 9]), 101, 101);
    expect([p.out, p.pad]).toEqual([
      [180, 101],
      [39, 0],
    ]);
    p = resolve(filled("blur", [4, 3]), 400, 300);
    expect([p.out, p.pad]).toEqual([
      [400, 300],
      [0, 0],
    ]);
    expect(placementIsIdentity(p)).toBe(true);
    expect(fills({ ...f, crop: { x: 0, y: 0, w: 0.5, h: 0.5 } })).toBe(false);
    expect(fills(filled("mirror", [0, 3]))).toBe(false);
    p = resolve({ ...f, quarter: 1 }, 400, 300);
    expect([p.out, p.pad]).toEqual([
      [400, 400],
      [50, 0],
    ]);
    expect(padded([3, 3], [5, 1])).toEqual({ out: [15, 3], at: [6, 0] });
    expect(frameLabel(filled("blur", [4, 5]))).toBe("4:5, filled with a blur");
  });

  it("follows the subject when there are no faces", () => {
    const f = frame({ aspect: [1, 1], anchor: "faces" });
    expect(resolve(f, 400, 300, [], [380, 150]).rect).toEqual([100, 0, 300, 300]);
    expect(resolve(f, 400, 300, [], null).rect).toEqual([50, 0, 300, 300]);
    expect(resolve(f, 400, 300, [face(20, 100, 40)], [380, 150]).rect).toEqual([0, 0, 300, 300]);
    expect(resolve({ ...f, anchor: "center" }, 400, 300, [], [380, 150]).rect).toEqual([50, 0, 300, 300]);
    expect(resolve({ ...f, quarter: 1 }, 400, 300, [], [380, 150]).rect).toEqual([0, 100, 300, 300]);
  });
});
