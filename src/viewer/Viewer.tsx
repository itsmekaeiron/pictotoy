import { animate, useMotionValue, useReducedMotion, type AnimationPlaybackControls, type MotionValue } from "motion/react";
import { useEffect, useMemo, useRef, type MutableRefObject, type ReactNode } from "react";
import { applyTo, invert, isAxisAligned, multiply, scaling, type Affine } from "../frame";
import type { ViewInfo } from "../ipc";
import { springs } from "../motion";
import { perf } from "../perf";
import { glide } from "./glide";
import { GpuLook, gpuAvailable, type GpuGrade } from "./gpuLook";
import { TileStore, canvasColorSpace, type TileRef } from "./tiles";

export type ViewerControls = {
  fit: () => void;
  actualSize: () => void;
  zoomBy: (factor: number) => void;
  toggleFitActual: () => void;
};

/**
 * How the source is framed on screen: `m` maps the source view's pixels to content pixels, and
 * the content is `w × h`. With `clip`, nothing outside the content is drawn (a crop).
 */
export type ViewFrame = { m: Affine; w: number; h: number; clip: boolean };

type Props = {
  before: ViewInfo | null;
  after: ViewInfo | null;
  compare: boolean;
  /** Framing of the source views (null: drawn as they are). */
  frame?: ViewFrame | null;
  /** The right side is already framed (a result), so it fills the content as it is. */
  afterIsResult?: boolean;
  /** A look applied on the GPU to what's drawn (not while comparing). */
  grade?: GpuGrade | null;
  /** Changing it re-fits the image (another file was selected). */
  fitKey: string;
  controls: MutableRefObject<ViewerControls | null>;
  /** Zoom as a percentage of actual pixels (device pixels), and whether the view is fitted. */
  onZoom: (percent: number, fitted: boolean) => void;
  onExpired: (view: number) => void;
  compareLabel: string;
  /** Drawn over the image; gets the content → screen mapping (screen = offset + content * scale). */
  overlay?: (geometry: { x: MotionValue<number>; y: MotionValue<number>; scale: MotionValue<number> }) => ReactNode;
  children?: ReactNode;
};

/** Up to 3200% of device pixels. */
const MAX_DEVICE_SCALE = 32;

const clamp = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));

/** Rubber-band resistance past an edge: the further you pull, the less it follows. */
function rubber(value: number, min: number, max: number, dimension: number) {
  const band = (d: number) => (1 - 1 / ((d * 0.55) / dimension + 1)) * dimension;
  if (value < min) return min - band(min - value);
  if (value > max) return max + band(value - max);
  return value;
}

function token(name: string) {
  return parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0;
}

export function Viewer({ before, after, compare, frame: framing = null, afterIsResult = false, grade = null, fitKey, controls, onZoom, onExpired, compareLabel, overlay, children }: Props) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const glCanvasRef = useRef<HTMLCanvasElement>(null);
  const gpu = useRef<GpuLook | null>(null);
  const handleRef = useRef<HTMLDivElement>(null);
  const ctxRef = useRef<CanvasRenderingContext2D | null>(null);
  const size = useRef({ w: 0, h: 0 });
  const fitted = useRef(true);
  const frame = useRef(0);
  const zoomAnimation = useRef<AnimationPlaybackControls | null>(null);
  const glides = useRef<(() => void)[]>([]);
  const splitGlide = useRef<(() => void) | null>(null);
  const reduced = useReducedMotion();

  // Image-space → CSS pixels: screen = offset + image * scale.
  const scale = useMotionValue(1);
  const x = useMotionValue(0);
  const y = useMotionValue(0);
  /** Divider position, 0–1 of the width. */
  const split = useMotionValue(0.5);

  const standInRef = useRef<ViewInfo | null>(null);
  const graded = !!grade && !compare && gpuAvailable;
  const live = useRef({ before, after, compare, reduced, onZoom, onExpired, framing, afterIsResult, grade: graded ? grade : null });
  live.current = { before, after, compare, reduced, onZoom, onExpired, framing, afterIsResult, grade: graded ? grade : null };

  const draw = useRef(() => {});
  const requestDraw = useRef(() => {
    if (!frame.current) frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      draw.current();
    });
  });

  const store = useMemo(
    () =>
      new TileStore(
        () => requestDraw.current(),
        (view) => live.current.onExpired(view),
      ),
    [],
  );
  useEffect(() => () => store.dispose(), [store]);

  // ---- geometry ------------------------------------------------------------------------------

  const dpr = () => window.devicePixelRatio || 1;
  /** The content's size: the framed source, or the view itself. */
  const dims = () => {
    const v = live.current.before ?? live.current.after;
    if (!v) return null;
    const f = live.current.framing;
    return f ? { w: f.w, h: f.h } : { w: v.width, h: v.height };
  };
  const fitScale = () => {
    const d = dims();
    const { w, h } = size.current;
    if (!d || w === 0 || h === 0) return 1;
    const pad = token("--space-6");
    return Math.min((w - 2 * pad) / d.w, (h - 2 * pad) / d.h, 1 / dpr());
  };
  const minScale = () => Math.min(fitScale(), 1 / dpr());
  const maxScale = () => MAX_DEVICE_SCALE / dpr();
  const bounds = (s: number) => {
    const d = dims() ?? { w: 0, h: 0 };
    const { w, h } = size.current;
    const axis = (view: number, content: number) =>
      content <= view ? [(view - content) / 2, (view - content) / 2] : [view - content, 0];
    const [minX, maxX] = axis(w, d.w * s);
    const [minY, maxY] = axis(h, d.h * s);
    return { minX, maxX, minY, maxY };
  };

  const stopAll = () => {
    glides.current.forEach((stop) => stop());
    glides.current = [];
    zoomAnimation.current?.stop();
    zoomAnimation.current = null;
    scale.stop();
    x.stop();
    y.stop();
  };

  /** Zoom to `target`, keeping the image point under (ax, ay) still, then settle inside bounds. */
  const zoomTo = (target: number, ax: number, ay: number, animated = true) => {
    stopAll();
    target = clamp(target, minScale(), maxScale());
    const s0 = scale.get();
    const x0 = x.get();
    const y0 = y.get();
    const b = bounds(target);
    const r = target / s0;
    const xEnd = clamp(ax - (ax - x0) * r, b.minX, b.maxX);
    const yEnd = clamp(ay - (ay - y0) * r, b.minY, b.maxY);
    if (!animated || live.current.reduced || s0 === 0) {
      scale.set(target);
      x.set(xEnd);
      y.set(yEnd);
      return;
    }
    // Interpolate scale geometrically so the anchor stays put, and blend in the bounds correction.
    const anchoredX = (k: number) => ax - (ax - x0) * k;
    const anchoredY = (k: number) => ay - (ay - y0) * k;
    zoomAnimation.current = animate(0, 1, {
      ...springs.smooth,
      onUpdate: (p) => {
        const k = Math.pow(r, p);
        scale.set(s0 * k);
        x.set(anchoredX(k) + p * (xEnd - anchoredX(r)));
        y.set(anchoredY(k) + p * (yEnd - anchoredY(r)));
      },
    });
  };

  /** Immediate zoom for direct manipulation (wheel, pinch). */
  const zoomAt = (ax: number, ay: number, target: number) => {
    stopAll();
    target = clamp(target, minScale(), maxScale());
    const r = target / scale.get();
    const b = bounds(target);
    scale.set(target);
    x.set(clamp(ax - (ax - x.get()) * r, b.minX, b.maxX));
    y.set(clamp(ay - (ay - y.get()) * r, b.minY, b.maxY));
    fitted.current = Math.abs(target - fitScale()) < 1e-6;
  };

  /** After a gesture: coast with the release velocity, then spring back inside the edges. */
  const settle = (momentum: boolean) => {
    const b = bounds(scale.get());
    const axes: [MotionValue<number>, number, number][] = [
      [x, b.minX, b.maxX],
      [y, b.minY, b.maxY],
    ];
    for (const [mv, min, max] of axes) {
      if (live.current.reduced) {
        mv.set(clamp(mv.get(), min, max));
        continue;
      }
      glides.current.push(glide(mv, { velocity: momentum ? mv.getVelocity() : 0, min, max, spring: springs.smooth }));
    }
  };

  const fit = (animated = true) => {
    const { w, h } = size.current;
    zoomTo(fitScale(), w / 2, h / 2, animated);
    fitted.current = true;
  };

  controls.current = {
    fit: () => fit(),
    actualSize: () => {
      zoomTo(1 / dpr(), size.current.w / 2, size.current.h / 2);
      fitted.current = false;
    },
    zoomBy: (factor) => {
      zoomTo(scale.get() * factor, size.current.w / 2, size.current.h / 2);
      fitted.current = false;
    },
    toggleFitActual: () => (fitted.current ? controls.current?.actualSize() : fit()),
  };

  // ---- drawing -------------------------------------------------------------------------------

  draw.current = () => {
    const canvas = canvasRef.current;
    const ctx = ctxRef.current;
    if (!canvas || !ctx) return;
    const ratio = dpr();
    const { w: W, h: H } = size.current;
    const { before, after, compare, framing, afterIsResult, grade } = live.current;
    const S = scale.get();
    const X = x.get();
    const Y = y.get();
    const splitX = clamp(split.get(), 0, 1) * W;

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    const coarse: TileRef[] = [];
    const fine: TileRef[] = [];

    // Both sides share the content's coordinates: a source view goes through the framing; a
    // result of another size (framed, upscaled) is drawn scaled to cover the same area.
    const base = before ?? after;
    const screen: Affine = [S, 0, 0, S, X, Y];
    const toContent = (v: ViewInfo): Affine => {
      if (framing && v === after && afterIsResult) return scaling(v.width > 0 ? framing.w / v.width : 1);
      const k = base && v.width > 0 ? base.width / v.width : 1;
      return framing ? multiply(framing.m, scaling(k)) : scaling(k);
    };
    /** View pixels → CSS pixels on screen. */
    const placeOf = (v: ViewInfo) => multiply(screen, toContent(v));
    const scaleOf = (m: Affine) => Math.hypot(m[0], m[1]);
    // The content's box on screen, when it's a crop.
    const clipBox = framing?.clip ? { x0: X, y0: Y, x1: X + framing.w * S, y1: Y + framing.h * S } : null;

    const drawLevel = (v: ViewInfo, level: number, left: number, right: number, smooth: boolean, missing: TileRef[]) => {
      const f = 2 ** level;
      const T = v.tile;
      const cols = Math.ceil(Math.ceil(v.width / f) / T);
      const rows = Math.ceil(Math.ceil(v.height / f) / T);
      // Level pixels → device pixels.
      const m = multiply([ratio, 0, 0, ratio, 0, 0], multiply(placeOf(v), scaling(f)));
      // The tiles under the visible part of the screen.
      const inv = invert(m);
      const top = clipBox ? Math.max(0, clipBox.y0) : 0;
      const bottom = clipBox ? Math.min(H, clipBox.y1) : H;
      const l = clipBox ? Math.max(left, clipBox.x0) : left;
      const r = clipBox ? Math.min(right, clipBox.x1) : right;
      if (r <= l || bottom <= top) return;
      const corners = [
        applyTo(inv, l * ratio, top * ratio),
        applyTo(inv, r * ratio, top * ratio),
        applyTo(inv, l * ratio, bottom * ratio),
        applyTo(inv, r * ratio, bottom * ratio),
      ];
      const tx0 = Math.max(0, Math.floor(Math.min(...corners.map((c) => c[0])) / T));
      const tx1 = Math.min(cols - 1, Math.floor(Math.max(...corners.map((c) => c[0])) / T));
      const ty0 = Math.max(0, Math.floor(Math.min(...corners.map((c) => c[1])) / T));
      const ty1 = Math.min(rows - 1, Math.floor(Math.max(...corners.map((c) => c[1])) / T));
      const upright = isAxisAligned(m);
      // Straightened tiles overlap by a fraction of a device pixel so their seams don't show.
      const overlap = upright ? 0 : 0.4 / scaleOf(m);
      ctx.imageSmoothingEnabled = smooth || !upright;
      ctx.imageSmoothingQuality = "high";
      for (let ty = ty0; ty <= ty1; ty++) {
        for (let tx = tx0; tx <= tx1; tx++) {
          const ref = { view: v.id, level, x: tx, y: ty };
          const bitmap = store.get(ref);
          if (!bitmap) {
            missing.push(ref);
            continue;
          }
          const bw = bitmap.width;
          const bh = bitmap.height;
          const p00 = applyTo(m, tx * T, ty * T);
          if (upright) {
            // Snap corners to device pixels so neighbouring tiles never leave a hairline gap
            // (turned and mirrored tiles too: neighbours share their corners).
            const q00 = p00.map(Math.round);
            const q10 = applyTo(m, tx * T + bw, ty * T).map(Math.round);
            const q01 = applyTo(m, tx * T, ty * T + bh).map(Math.round);
            ctx.setTransform((q10[0] - q00[0]) / bw, (q10[1] - q00[1]) / bw, (q01[0] - q00[0]) / bh, (q01[1] - q00[1]) / bh, q00[0], q00[1]);
            ctx.drawImage(bitmap, 0, 0);
          } else {
            ctx.setTransform(m[0], m[1], m[2], m[3], p00[0], p00[1]);
            ctx.drawImage(bitmap, -overlap, -overlap, bw + 2 * overlap, bh + 2 * overlap);
          }
        }
      }
      ctx.setTransform(1, 0, 0, 1, 0, 0);
    };

    const clipTo = (left: number, right: number) => {
      let x0 = left;
      let x1 = right;
      let y0 = 0;
      let y1 = H;
      if (clipBox) {
        x0 = Math.max(x0, clipBox.x0);
        x1 = Math.min(x1, clipBox.x1);
        y0 = Math.max(y0, clipBox.y0);
        y1 = Math.min(y1, clipBox.y1);
      }
      ctx.beginPath();
      const rx = Math.round(x0 * ratio);
      const ry = Math.round(y0 * ratio);
      ctx.rect(rx, ry, Math.max(0, Math.round(x1 * ratio) - rx), Math.max(0, Math.round(y1 * ratio) - ry));
      ctx.clip();
    };

    const drawView = (v: ViewInfo, left: number, right: number) => {
      if (right <= left) return;
      ctx.save();
      clipTo(left, right);
      const device = scaleOf(placeOf(v)) * ratio;
      const level = clamp(Math.floor(Math.log2(1 / device)), 0, v.levels - 1);
      // The coarsest level (one or two tiles) stands in while sharper tiles load.
      if (level !== v.levels - 1) drawLevel(v, v.levels - 1, left, right, true, coarse);
      drawLevel(v, level, left, right, device * 2 ** level < 1, fine);
      ctx.restore();
    };

    // While a new view of the same image (another look) loads, the previous one stands in.
    const standIn = standInRef.current;
    if (before && standIn && standIn.id !== before.id) {
      const left = 0;
      const right = compare ? splitX : W;
      ctx.save();
      clipTo(left, right);
      const device = scaleOf(placeOf(standIn)) * ratio;
      const level = clamp(Math.floor(Math.log2(1 / device)), 0, standIn.levels - 1);
      drawLevel(standIn, standIn.levels - 1, left, right, true, []);
      drawLevel(standIn, level, left, right, device * 2 ** level < 1, []);
      ctx.restore();
    }
    const fineBefore = fine.length;
    if (before) drawView(before, 0, compare ? splitX : W);
    // The look on the GPU: the canvas as drawn, through the look's table.
    let gpuShown = false;
    if (grade && glCanvasRef.current) {
      try {
        if (!gpu.current || gpu.current.lost) gpu.current = new GpuLook(glCanvasRef.current);
        gpu.current.setSource(canvas);
        gpu.current.render(grade);
        gpuShown = true;
      } catch {
        gpu.current = null;
      }
    }
    if (before) {
      const placeholderMissing = coarse.some((t) => t.view === before.id);
      // Each grade is a picture of its own, for timing edits.
      const picture = gpuShown && grade ? `${before.id}|${grade.lut.key}|${grade.strength}` : before.id;
      perf.viewDrawn(picture, fine.length === fineBefore && !placeholderMissing, !placeholderMissing);
    }
    // Once the new view has everything on screen, drop the stand-in.
    if (before && standIn && fine.length === fineBefore && coarse.every((t) => t.view !== before.id)) {
      standInRef.current = null;
      store.retain([before.id, after?.id].filter((id): id is number => id !== undefined));
    }
    if (compare && after) drawView(after, splitX, W);
    if (handleRef.current) handleRef.current.style.transform = `translateX(${splitX}px)`;

    // Load what's missing: placeholders first, then sharp tiles from the center outwards.
    const cx = W / 2;
    const cy = H / 2;
    const distance = (t: TileRef) => {
      const v = t.view === before?.id ? before : after;
      if (!v) return 0;
      const span = v.tile * 2 ** t.level;
      const [px, py] = applyTo(placeOf(v), (t.x + 0.5) * span, (t.y + 0.5) * span);
      return Math.hypot(px - cx, py - cy);
    };
    fine.sort((a, b) => distance(a) - distance(b));
    store.request([...coarse, ...fine]);
  };

  // ---- lifecycle -----------------------------------------------------------------------------

  useEffect(() => {
    const canvas = canvasRef.current!;
    ctxRef.current = canvas.getContext("2d", { colorSpace: canvasColorSpace });
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      size.current = { w: width, h: height };
      const ratio = dpr();
      canvas.width = Math.round(width * ratio);
      canvas.height = Math.round(height * ratio);
      const gl = glCanvasRef.current;
      if (gl) {
        gl.width = canvas.width;
        gl.height = canvas.height;
      }
      if (fitted.current) fit(false);
      else {
        const b = bounds(scale.get());
        x.set(clamp(x.get(), b.minX, b.maxX));
        y.set(clamp(y.get(), b.minY, b.maxY));
      }
      requestDraw.current();
    });
    observer.observe(wrapRef.current!);
    const unsubscribe = [scale, x, y, split].map((mv) => mv.on("change", () => requestDraw.current()));
    const unsubscribeZoom = scale.on("change", (s) => live.current.onZoom(Math.round(s * dpr() * 100), fitted.current));
    return () => {
      observer.disconnect();
      unsubscribe.forEach((u) => u());
      unsubscribeZoom();
      cancelAnimationFrame(frame.current);
      frame.current = 0; // a remount (StrictMode, HMR) must be able to schedule again
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // A new file, the first view of it, or new content (a crop): fit.
  const shownDims = framing ? { width: framing.w, height: framing.h } : (before ?? after);
  const dimsKey = `${fitKey}|${shownDims?.width}x${shownDims?.height}`;
  useEffect(() => {
    fitted.current = true;
    fit(false);
    live.current.onZoom(Math.round(scale.get() * dpr() * 100), true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [dimsKey]);

  // Switching between views of the same image keeps the old one on screen until the new one's
  // tiles arrive, so changing a look never flashes.
  const lastBefore = useRef<ViewInfo | null>(null);
  useEffect(() => {
    const last = lastBefore.current;
    if (before && last && last.id !== before.id && last.width === before.width && last.height === before.height) {
      standInRef.current = standInRef.current ?? last;
    } else if (!before || !last || last.width !== before.width || last.height !== before.height) {
      standInRef.current = null;
    }
    lastBefore.current = before;
    const keep = [before?.id, after?.id, standInRef.current?.id].filter((id): id is number => id !== undefined);
    store.retain(keep);
    requestDraw.current();
  }, [before, after, compare, store]);

  // A new framing (turning, straightening) redraws; the content's size changing re-fits above.
  // So does another grade: the strength slider only changes a uniform.
  useEffect(() => {
    requestDraw.current();
  }, [framing, graded, grade]);
  // Build the GPU program up front: compiling it on the first look would delay that look.
  useEffect(() => {
    if (gpuAvailable && glCanvasRef.current) {
      try {
        gpu.current = new GpuLook(glCanvasRef.current);
      } catch {
        gpu.current = null;
      }
    }
    // Not disposed: a lost context can't come back on the same canvas (StrictMode remounts);
    // it goes with the canvas.
    return () => {
      gpu.current = null;
    };
  }, []);

  // Wheel and pinch need a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const wrap = wrapRef.current!;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      if (!dims()) return;
      const rect = wrap.getBoundingClientRect();
      const ax = e.clientX - rect.left;
      const ay = e.clientY - rect.top;
      // Pinch arrives as ctrl+wheel. A notched mouse wheel zooms; trackpad scrolling pans.
      const lines = e.deltaMode === 1;
      const notched = lines || (e.deltaX === 0 && Number.isInteger(e.deltaY) && Math.abs(e.deltaY) >= 50);
      if (e.ctrlKey || notched) {
        const speed = e.ctrlKey ? 0.01 : lines ? 0.06 : 0.002;
        zoomAt(ax, ay, scale.get() * Math.exp(-e.deltaY * speed));
      } else {
        stopAll();
        const b = bounds(scale.get());
        x.set(clamp(x.get() - e.deltaX, b.minX, b.maxX));
        y.set(clamp(y.get() - e.deltaY, b.minY, b.maxY));
        fitted.current = false;
      }
    };
    wrap.addEventListener("wheel", onWheel, { passive: false });
    return () => wrap.removeEventListener("wheel", onWheel);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // ---- pan -----------------------------------------------------------------------------------

  const pan = useRef<{ id: number; px: number; py: number; x0: number; y0: number; moved: boolean } | null>(null);

  const onPointerDown = (e: React.PointerEvent) => {
    if ((e.button !== 0 && e.button !== 1) || !dims()) return;
    stopAll();
    e.currentTarget.setPointerCapture(e.pointerId);
    pan.current = { id: e.pointerId, px: e.clientX, py: e.clientY, x0: x.get(), y0: y.get(), moved: false };
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const p = pan.current;
    if (!p || p.id !== e.pointerId) return;
    const dx = e.clientX - p.px;
    const dy = e.clientY - p.py;
    if (!p.moved && Math.hypot(dx, dy) < 3) return;
    p.moved = true;
    fitted.current = false;
    const b = bounds(scale.get());
    x.set(rubber(p.x0 + dx, b.minX, b.maxX, size.current.w));
    y.set(rubber(p.y0 + dy, b.minY, b.maxY, size.current.h));
  };
  const onPointerUp = (e: React.PointerEvent) => {
    const p = pan.current;
    if (!p || p.id !== e.pointerId) return;
    pan.current = null;
    settle(p.moved);
  };
  const onDoubleClick = (e: React.MouseEvent) => {
    const rect = e.currentTarget.getBoundingClientRect();
    if (fitted.current) {
      zoomTo(1 / dpr(), e.clientX - rect.left, e.clientY - rect.top);
      fitted.current = false;
    } else fit();
  };

  // ---- compare divider -----------------------------------------------------------------------

  const dragSplit = useRef<number | null>(null);
  const onSplitDown = (e: React.PointerEvent) => {
    e.stopPropagation();
    splitGlide.current?.();
    split.stop();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragSplit.current = e.pointerId;
  };
  const onSplitMove = (e: React.PointerEvent) => {
    if (dragSplit.current !== e.pointerId) return;
    const rect = wrapRef.current!.getBoundingClientRect();
    split.set(rubber(e.clientX - rect.left, 0, rect.width, rect.width) / rect.width);
  };
  const onSplitUp = (e: React.PointerEvent) => {
    if (dragSplit.current !== e.pointerId) return;
    dragSplit.current = null;
    if (live.current.reduced) {
      split.set(clamp(split.get(), 0, 1));
      return;
    }
    splitGlide.current = glide(split, {
      velocity: split.getVelocity(),
      min: 0,
      max: 1,
      spring: springs.snappy,
      timeConstant: 0.25,
      restSpeed: 0.005,
      restDelta: 0.001,
    });
  };
  const onSplitKey = (e: React.KeyboardEvent) => {
    const steps: Record<string, number> = { ArrowLeft: -0.05, ArrowRight: 0.05 };
    let target: number | null = null;
    if (e.key in steps) target = clamp(split.get() + steps[e.key] * (e.shiftKey ? 4 : 1), 0, 1);
    else if (e.key === "Home") target = 0;
    else if (e.key === "End") target = 1;
    if (target === null) return;
    e.preventDefault();
    splitGlide.current?.();
    if (live.current.reduced) split.set(target);
    else animate(split, target, springs.snappy);
  };

  return (
    <div
      ref={wrapRef}
      className="viewer"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={onDoubleClick}
    >
      <canvas
        ref={canvasRef}
        className={`viewer-canvas${graded ? " source-hidden" : ""}`}
        role="img"
        aria-label={compare ? compareLabel : "Image preview"}
        aria-hidden={graded || undefined}
      />
      <canvas
        ref={glCanvasRef}
        className="viewer-canvas graded"
        style={graded ? undefined : { display: "none" }}
        role={graded ? "img" : undefined}
        aria-label={graded ? "Image preview" : undefined}
        aria-hidden={graded ? undefined : true}
      />
      {compare && (
        <div
          ref={handleRef}
          className="compare-handle"
          role="slider"
          tabIndex={0}
          aria-label="Compare divider: original on the left, result on the right"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(clamp(split.get(), 0, 1) * 100)}
          onPointerDown={onSplitDown}
          onPointerMove={onSplitMove}
          onPointerUp={onSplitUp}
          onPointerCancel={onSplitUp}
          onKeyDown={onSplitKey}
          onDoubleClick={(e) => e.stopPropagation()}
        >
          <span className="compare-knob" aria-hidden="true" />
        </div>
      )}
      {overlay?.({ x, y, scale })}
      {children}
    </div>
  );
}
