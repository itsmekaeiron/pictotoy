// Framing geometry: quarter turns, flips, straightening and the crop. Mirrors
// src-tauri/src/frame.rs (`resolve` must give the same crop), plus the matrices the viewer draws
// with. Coordinates: the source is turned clockwise, then flipped (the "turned" image, tw × th);
// straightening rotates it about its centre on a canvas of that size; the crop is an upright
// rectangle on the canvas that never leaves the rotated photo.

export type Anchor = "center" | "faces";

/**
 * What goes around the photo when its shape doesn't fit: the whole photo is kept and the rest of
 * the shape filled. Never invented content.
 */
export type Fill = { mode: "blur" } | { mode: "mirror" } | { mode: "color"; color: [number, number, number] };

/** A crop on the straightened canvas, in fractions of the turned image's width and height. */
export type CropRect = { x: number; y: number; w: number; h: number };

export type FrameSettings = {
  /** Clockwise quarter turns, 0–3. */
  quarter: number;
  flipH: boolean;
  flipV: boolean;
  /** Degrees, −45…45; positive turns the picture clockwise. */
  angle: number;
  /** Width : height of the crop (whole numbers); null keeps the photo's shape. */
  aspect: [number, number] | null;
  /** A crop the user placed; null lets the largest crop that fits be placed automatically. */
  crop: CropRect | null;
  anchor: Anchor;
  /** Keep the whole photo and fill around it to `aspect`, instead of cropping. */
  fill?: Fill | null;
  /** The crop's shape isn't held while dragging (the app's own; Rust ignores it). */
  free?: boolean;
};

export const MAX_ANGLE = 45;

export const NO_FRAME: FrameSettings = { quarter: 0, flipH: false, flipV: false, angle: 0, aspect: null, crop: null, anchor: "faces" };

export type Box = { x: number; y: number; width: number; height: number };

/** [x, y, width, height]. */
export type Rect = [number, number, number, number];

export type Placement = {
  turned: [number, number];
  angle: number;
  /** The crop on the canvas, in pixels; whole pixels when the angle is 0. */
  rect: Rect;
  /** The saved size: the crop, or with a fill the shape around it. */
  out: [number, number];
  /** Where the photo sits in `out` when it's filled around ([0, 0] otherwise). */
  pad: [number, number];
  /** Faces not wholly inside the crop. */
  cutFaces: number;
};

const EPS = 1e-6;

function cleanAngle(a: number) {
  return Number.isFinite(a) ? Math.min(MAX_ANGLE, Math.max(-MAX_ANGLE, a)) : 0;
}

export function isIdentity(f: FrameSettings | null | undefined) {
  return !f || (f.quarter % 4 === 0 && !f.flipH && !f.flipV && cleanAngle(f.angle) === 0 && !f.aspect && !f.crop);
}

export function turnedSize(f: FrameSettings, w: number, h: number): [number, number] {
  return f.quarter % 2 === 1 ? [h, w] : [w, h];
}

/** Whether the photo is kept whole and filled around (a shape, no crop placed by hand). */
export function fills(f: FrameSettings | null | undefined): f is FrameSettings & { fill: Fill; aspect: [number, number] } {
  return !!f && !!f.fill && !f.crop && !!f.aspect && f.aspect[0] > 0 && f.aspect[1] > 0;
}

/** Whether the automatic crop looks at the subject: faces, or else what stands out. */
export function wantsFaces(f: FrameSettings | null | undefined) {
  return !!f && !f.crop && f.anchor === "faces" && !isIdentity(f) && !fills(f);
}

/** The size of `aspect` that holds `inner` whole, and where `inner` sits in it (centred). */
export function padded([iw, ih]: [number, number], aspect: [number, number]): { out: [number, number]; at: [number, number] } {
  const a = Math.max(1, aspect[0]) / Math.max(1, aspect[1]);
  const [w, h] = iw / ih < a ? [Math.max(Math.round(ih * a), iw), ih] : [iw, Math.max(Math.round(iw / a), ih)];
  return { out: [w, h], at: [Math.floor((w - iw) / 2), Math.floor((h - ih) / 2)] };
}

/** The photo's own size inside `out`. */
export function innerSize(p: Placement): [number, number] {
  return p.angle === 0 ? [Math.trunc(p.rect[2]), Math.trunc(p.rect[3])] : [Math.max(1, Math.round(p.rect[2])), Math.max(1, Math.round(p.rect[3]))];
}

/** The straightened canvas: rotation about the centre and the test that a crop fits. */
export class FrameCanvas {
  readonly cos: number;
  readonly sin: number;
  constructor(
    readonly tw: number,
    readonly th: number,
    angle: number,
  ) {
    const r = (cleanAngle(angle) * Math.PI) / 180;
    this.cos = Math.cos(r);
    this.sin = Math.sin(r);
  }

  /** A canvas point back in the turned image. */
  unrotate(x: number, y: number): [number, number] {
    const dx = x - this.tw / 2;
    const dy = y - this.th / 2;
    return [this.cos * dx + this.sin * dy + this.tw / 2, -this.sin * dx + this.cos * dy + this.th / 2];
  }

  rotate(x: number, y: number): [number, number] {
    const dx = x - this.tw / 2;
    const dy = y - this.th / 2;
    return [this.cos * dx - this.sin * dy + this.tw / 2, this.sin * dx + this.cos * dy + this.th / 2];
  }

  holds([x, y, w, h]: Rect) {
    const tol = EPS * Math.max(this.tw, this.th);
    return (
      [
        [x, y],
        [x + w, y],
        [x, y + h],
        [x + w, y + h],
      ] as const
    ).every(([px, py]) => {
      const [u, v] = this.unrotate(px, py);
      return u >= -tol && v >= -tol && u <= this.tw + tol && v <= this.th + tol;
    });
  }

  /** The largest `aspect` (width / height) crop centred on the canvas. */
  largest(aspect: number): [number, number] {
    const c = Math.abs(this.cos);
    const s = Math.abs(this.sin);
    const w = Math.min(this.tw / (c + s / aspect), this.th / (s + c / aspect));
    return [w, w / aspect];
  }

  /** `w × h` centred as near (cx, cy) as fits. */
  place(w: number, h: number, cx: number, cy: number): Rect {
    const rect = (x: number, y: number): Rect => [x - w / 2, y - h / 2, w, h];
    if (this.holds(rect(cx, cy))) return rect(cx, cy);
    const reach = (from: [number, number], to: [number, number]): [number, number] => {
      const at = (t: number): [number, number] => [from[0] + t * (to[0] - from[0]), from[1] + t * (to[1] - from[1])];
      if (this.holds(rect(...at(1)))) return to;
      let lo = 0;
      let hi = 1;
      for (let i = 0; i < 48; i++) {
        const mid = (lo + hi) / 2;
        if (this.holds(rect(...at(mid)))) lo = mid;
        else hi = mid;
      }
      return at(lo);
    };
    let p = reach([this.tw / 2, this.th / 2], [cx, cy]);
    for (let i = 0; i < 3; i++) {
      const p0 = p;
      p = reach(p, [cx, p[1]]);
      p = reach(p, [p[0], cy]);
      if (Math.abs(p[0] - p0[0]) + Math.abs(p[1] - p0[1]) < 1e-9) break;
    }
    return rect(p[0], p[1]);
  }

  /** As far from `from` (which fits) toward `to` as still fits. */
  toward(from: Rect, to: Rect): Rect {
    if (this.holds(to)) return to;
    const at = (t: number) => from.map((v, i) => v + t * (to[i] - v)) as Rect;
    let lo = 0;
    let hi = 1;
    for (let i = 0; i < 32; i++) {
      const mid = (lo + hi) / 2;
      if (this.holds(at(mid))) lo = mid;
      else hi = mid;
    }
    return at(lo);
  }
}

/** A source point moved by the quarter turns and flips. */
function turnPoint(f: FrameSettings, w: number, h: number, x: number, y: number): [number, number] {
  for (let i = 0; i < f.quarter % 4; i++) {
    [x, y] = [h - y, x];
    [w, h] = [h, w];
  }
  if (f.flipH) x = w - x;
  if (f.flipV) y = h - y;
  return [x, y];
}

function faceBox(f: FrameSettings, canvas: FrameCanvas, w: number, h: number, s: Box): Rect {
  const pts = (
    [
      [s.x, s.y],
      [s.x + s.width, s.y],
      [s.x, s.y + s.height],
      [s.x + s.width, s.y + s.height],
    ] as const
  ).map(([x, y]) => canvas.rotate(...turnPoint(f, w, h, x, y)));
  const xs = pts.map((p) => p[0]);
  const ys = pts.map((p) => p[1]);
  return [Math.min(...xs), Math.min(...ys), Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)];
}

/**
 * Where `f`'s crop sits on a `w × h` source with `faces` (source pixels), or with no faces
 * `focus`, the centre of what stands out. Same as Rust.
 */
export function resolve(f: FrameSettings, w: number, h: number, faces: Box[] = [], focus: [number, number] | null = null): Placement {
  w = Math.max(1, w);
  h = Math.max(1, h);
  const [tw, th] = turnedSize(f, w, h);
  const angle = cleanAngle(f.angle);
  const canvas = new FrameCanvas(tw, th, angle);
  const boxes = faces.map((s) => faceBox(f, canvas, w, h, s));
  let rect: Rect;
  const c = f.crop;
  if (c && c.w > 0 && c.h > 0) {
    const cw = c.w * tw;
    const ch = c.h * th;
    const [mw] = canvas.largest(cw / ch);
    const k = Math.min(mw / cw, 1);
    rect = canvas.place(cw * k, ch * k, c.x * tw + cw / 2, c.y * th + ch / 2);
  } else {
    // Filled around: the whole (straightened) photo, its own shape.
    const aspect = f.aspect && f.aspect[0] > 0 && f.aspect[1] > 0 && !fills(f) ? f.aspect[0] / f.aspect[1] : tw / th;
    const [cw, ch] = canvas.largest(aspect);
    let cx = tw / 2;
    let cy = th / 2;
    if (f.anchor === "faces" && boxes.length > 0) {
      const x0 = Math.min(...boxes.map((b) => b[0]));
      const y0 = Math.min(...boxes.map((b) => b[1]));
      const x1 = Math.max(...boxes.map((b) => b[0] + b[2]));
      const y1 = Math.max(...boxes.map((b) => b[1] + b[3]));
      cx = (x0 + x1) / 2;
      cy = (y0 + y1) / 2;
    } else if (f.anchor === "faces" && focus) {
      [cx, cy] = canvas.rotate(...turnPoint(f, w, h, focus[0], focus[1]));
    }
    rect = canvas.place(cw, ch, cx, cy);
  }
  let out: [number, number];
  if (angle === 0) {
    // Rust's f64::round rounds halves away from zero; these are never negative.
    const x = Math.min(Math.max(Math.round(rect[0]), 0), tw - 1);
    const y = Math.min(Math.max(Math.round(rect[1]), 0), th - 1);
    const rw = Math.min(Math.max(Math.round(rect[2]), 1), tw - x);
    const rh = Math.min(Math.max(Math.round(rect[3]), 1), th - y);
    rect = [x, y, rw, rh];
    out = [rw, rh];
  } else {
    out = [Math.max(1, Math.round(rect[2])), Math.max(1, Math.round(rect[3]))];
  }
  const tol = 0.5;
  const cutFaces = boxes.filter(
    (b) => b[0] < rect[0] - tol || b[1] < rect[1] - tol || b[0] + b[2] > rect[0] + rect[2] + tol || b[1] + b[3] > rect[1] + rect[3] + tol,
  ).length;
  let pad: [number, number] = [0, 0];
  if (fills(f)) ({ out, at: pad } = padded(out, f.aspect));
  return { turned: [tw, th], angle, rect, out, pad, cutFaces };
}

export function placementIsIdentity(p: Placement) {
  return (
    p.angle === 0 &&
    p.rect[0] === 0 &&
    p.rect[1] === 0 &&
    p.rect[2] === p.turned[0] &&
    p.rect[3] === p.turned[1] &&
    p.out[0] === p.turned[0] &&
    p.out[1] === p.turned[1]
  );
}

// ---- turning and flipping what's on screen -------------------------------------------------------

/**
 * `f` with the picture turned a quarter clockwise as it's seen. The crop and its shape turn
 * along. (Turning a mirrored image is mirroring the turned one the other way.)
 */
export function turnFrame(f: FrameSettings, clockwise = true): FrameSettings {
  const crop = f.crop;
  return {
    ...f,
    quarter: (f.quarter + (clockwise ? 1 : 3)) % 4,
    flipH: f.flipV,
    flipV: f.flipH,
    aspect: f.aspect ? [f.aspect[1], f.aspect[0]] : null,
    crop: crop
      ? clockwise
        ? { x: 1 - crop.y - crop.h, y: crop.x, w: crop.h, h: crop.w }
        : { x: crop.y, y: 1 - crop.x - crop.w, w: crop.h, h: crop.w }
      : null,
  };
}

/** `f` with the picture mirrored as it's seen: left–right (`horizontal`) or top–bottom. */
export function flipFrame(f: FrameSettings, horizontal: boolean): FrameSettings {
  const crop = f.crop;
  return {
    ...f,
    flipH: horizontal ? !f.flipH : f.flipH,
    flipV: horizontal ? f.flipV : !f.flipV,
    angle: f.angle === 0 ? 0 : -f.angle,
    crop: crop ? (horizontal ? { ...crop, x: 1 - crop.x - crop.w } : { ...crop, y: 1 - crop.y - crop.h }) : null,
  };
}

// ---- matrices -----------------------------------------------------------------------------------

/** A 2D affine map as the canvas takes it: x' = a·x + c·y + e, y' = b·x + d·y + f. */
export type Affine = [number, number, number, number, number, number];

export const IDENTITY: Affine = [1, 0, 0, 1, 0, 0];

/** `m ∘ n`: n first, then m. */
export function multiply(m: Affine, n: Affine): Affine {
  return [
    m[0] * n[0] + m[2] * n[1],
    m[1] * n[0] + m[3] * n[1],
    m[0] * n[2] + m[2] * n[3],
    m[1] * n[2] + m[3] * n[3],
    m[0] * n[4] + m[2] * n[5] + m[4],
    m[1] * n[4] + m[3] * n[5] + m[5],
  ];
}

export function invert(m: Affine): Affine {
  const det = m[0] * m[3] - m[1] * m[2];
  return [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det, (m[2] * m[5] - m[3] * m[4]) / det, (m[1] * m[4] - m[0] * m[5]) / det];
}

export function applyTo(m: Affine, x: number, y: number): [number, number] {
  return [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
}

export const scaling = (k: number): Affine => [k, 0, 0, k, 0, 0];
export const translation = (x: number, y: number): Affine => [1, 0, 0, 1, x, y];

/** Whether `m` keeps rectangles upright (no rotation other than quarter turns). */
export function isAxisAligned(m: Affine) {
  return (Math.abs(m[1]) < 1e-9 && Math.abs(m[2]) < 1e-9) || (Math.abs(m[0]) < 1e-9 && Math.abs(m[3]) < 1e-9);
}

/** Source pixels (w × h) → the straightened canvas. */
export function canvasMatrix(f: FrameSettings, w: number, h: number): Affine {
  let m = IDENTITY;
  let cw = w;
  let ch = h;
  for (let i = 0; i < f.quarter % 4; i++) {
    m = multiply([0, 1, -1, 0, ch, 0], m);
    [cw, ch] = [ch, cw];
  }
  if (f.flipH) m = multiply([-1, 0, 0, 1, cw, 0], m);
  if (f.flipV) m = multiply([1, 0, 0, -1, 0, ch], m);
  const canvas = new FrameCanvas(cw, ch, f.angle);
  const { cos: c, sin: s } = canvas;
  const cx = cw / 2;
  const cy = ch / 2;
  return multiply([c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy], m);
}

/** Source pixels → the cropped result's pixels. */
export function cropMatrix(f: FrameSettings, w: number, h: number, p: Placement): Affine {
  return multiply(translation(-p.rect[0], -p.rect[1]), canvasMatrix(f, w, h));
}

// ---- labels -------------------------------------------------------------------------------------

export const ASPECTS: { label: string; aspect: [number, number] | null; free?: boolean }[] = [
  { label: "Original", aspect: null },
  { label: "Free", aspect: null, free: true },
  { label: "1:1", aspect: [1, 1] },
  { label: "4:5", aspect: [4, 5] },
  { label: "3:2", aspect: [3, 2] },
  { label: "16:9", aspect: [16, 9] },
];

const FILL_WORDS: Record<Fill["mode"], string> = { blur: "filled with a blur", mirror: "edges mirrored", color: "filled with a colour" };

/** Plain words for a frame, e.g. "a 4:5 crop, turned right". */
export function frameLabel(f: FrameSettings | null | undefined) {
  if (isIdentity(f) || !f) return "the original framing";
  const parts: string[] = [];
  if (fills(f)) parts.push(`${f.aspect[0]}:${f.aspect[1]}, ${FILL_WORDS[f.fill.mode]}`);
  else if (f.aspect) parts.push(`a ${f.aspect[0]}:${f.aspect[1]} crop`);
  else if (f.crop) parts.push("a free crop");
  const q = f.quarter % 4;
  if (q === 1) parts.push("turned right");
  else if (q === 2) parts.push("turned upside down");
  else if (q === 3) parts.push("turned left");
  if (f.flipH) parts.push("mirrored");
  if (f.flipV) parts.push("flipped");
  if (cleanAngle(f.angle) !== 0) parts.push(`straightened ${Math.abs(f.angle).toFixed(1)}°`);
  return parts.join(", ");
}
