// The Frame tab: turn, mirror, straighten and crop, with the crop drawn on the photo.
import { ArrowLeftRight, Check, FlipHorizontal2, FlipVertical2, RotateCcw, RotateCcwSquare, RotateCwSquare, X } from "lucide-react";
import { animate, motion, useMotionValue, useReducedMotion, useTransform } from "motion/react";
import { useEffect, useMemo, useRef } from "react";
import { create } from "zustand";
import { Toggle } from "./controls";
import { EditScope } from "./EditScope";
import {
  ASPECTS,
  FrameCanvas,
  NO_FRAME,
  canvasMatrix,
  cropMatrix,
  fills,
  flipFrame,
  isIdentity,
  multiply,
  resolve,
  scaling,
  translation,
  turnFrame,
  type Affine,
  type Box,
  type Fill,
  type FrameSettings,
  type Placement,
  type Rect,
} from "./frame";
import { useInspectorTab } from "./inspector";
import { springs } from "./motion";
import type { Warning } from "./ipc";
import { Control } from "./LookStudio";
import type { ViewerGeometry } from "./Retouch";
import { editsInView, hasOwn, useWorkspaceStore, type QueueItem } from "./store";
import type { ViewFrame } from "./viewer/Viewer";

/** Live state of the crop on screen, for the grid. */
export const useFrameUi = create<{ dragging: boolean; straightening: boolean }>(() => ({ dragging: false, straightening: false }));

/** The faces the crop can follow: the ones the detector found (in source pixels). */
export function frameFaces(item: QueueItem | null | undefined): Box[] {
  return (item?.people ?? []).filter((p) => !p.drawn).map((p) => p.subject);
}

/** No framing: null; a frame that leaves the photo as it is counts as none. */
export const tidy = (f: FrameSettings | null): FrameSettings | null => (isIdentity(f) ? null : f);

/**
 * How the viewer shows a source view of \`vw × vh\` (\`k\` view pixels per source pixel): while
 * editing, the whole straightened photo with the crop drawn on it; otherwise the crop alone.
 */
export function viewFraming(
  frame: FrameSettings | null,
  vw: number,
  vh: number,
  k: number,
  faces: Box[],
  editing: boolean,
  focus: [number, number] | null = null,
): { placement: Placement; view: ViewFrame | null; source: Affine } {
  const f = frame ?? NO_FRAME;
  const scaled = faces.map((b) => ({ x: b.x * k, y: b.y * k, width: b.width * k, height: b.height * k }));
  const placement = resolve(f, vw, vh, scaled, focus && [focus[0] * k, focus[1] * k]);
  let view: ViewFrame | null = null;
  // Filled around: the result as it will be saved, also while editing (there's no crop to move).
  if (fills(f)) {
    const [px, py] = placement.pad;
    view = {
      m: multiply(translation(px, py), cropMatrix(f, vw, vh, placement)),
      w: placement.out[0],
      h: placement.out[1],
      clip: true,
      inner: [px, py, placement.rect[2], placement.rect[3]],
      fill: f.fill,
      // Rust blurs a 1/40 copy with σ 1.5: about 60 full-size pixels.
      blur: 60 * k,
    };
  } else if (editing) view = { m: canvasMatrix(f, vw, vh), w: placement.turned[0], h: placement.turned[1], clip: false };
  else if (!isIdentity(frame)) view = { m: cropMatrix(f, vw, vh, placement), w: placement.rect[2], h: placement.rect[3], clip: true };
  // Source pixels → content pixels, for drawing on the photo (faces).
  const source = multiply(view?.m ?? [1, 0, 0, 1, 0, 0], scaling(k));
  return { placement, view, source };
}

/** The fix offered when a crop is small for the size asked: upscale 2×, with AI when it can run. */
export function useCropSmallFix() {
  const upscaler = useWorkspaceStore((s) => s.upscaler);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  const ai = !!upscaler?.available;
  return {
    label: ai ? "Upscale 2× with AI" : "Upscale 2×",
    run: () => updateSettings({ upscale: { factor: 2, model: ai ? "photo" : "lanczos", denoise: 100 } }),
  };
}

/** The ways to fit a shape: crop, or keep the whole photo and fill around it. */
const FILLS: { id: "crop" | Fill["mode"]; label: string; hint: string; fill: (was: Fill | null | undefined) => Fill | null }[] = [
  { id: "crop", label: "Crop", hint: "Cut the photo to the shape", fill: () => null },
  { id: "blur", label: "Blur", hint: "Fill around the photo with a soft blur of itself", fill: () => ({ mode: "blur" }) },
  { id: "mirror", label: "Mirror", hint: "Fill around the photo with its edges mirrored", fill: () => ({ mode: "mirror" }) },
  {
    id: "color",
    label: "Colour",
    hint: "Fill around the photo with one colour",
    fill: (was) => (was?.mode === "color" ? was : { mode: "color", color: [255, 255, 255] }),
  },
];

const toHex = (c: [number, number, number]) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
const fromHex = (h: string): [number, number, number] => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16) || 0) as [number, number, number];

const FRAME_KINDS = new Set(["framed", "cropSmall", "frameAnimation"]);

export function FramePanel() {
  const item = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const frame = useWorkspaceStore((s) => editsInView(s).frame) ?? null;
  const setEdit = useWorkspaceStore((s) => s.setEdit);
  const restoreFrame = useWorkspaceStore((s) => s.restoreFrame);
  const detectFaces = useWorkspaceStore((s) => s.detectFaces);
  const setTab = useInspectorTab((s) => s.setTab);
  const fix = useCropSmallFix();
  const f = frame ?? NO_FRAME;
  const info = item?.inspection?.info;

  // What Esc goes back to: the framing when the tab opened (per photo).
  const snapshot = useRef<{ id: string; own: FrameSettings | null | undefined; fallback: FrameSettings | null } | null>(null);
  useEffect(() => {
    if (!item) return;
    const s = useWorkspaceStore.getState();
    if (snapshot.current?.id !== item.id)
      snapshot.current = { id: item.id, own: hasOwn(item, "frame") ? item.own!.frame : undefined, fallback: s.settings.frame };
  }, [item]);

  // The crop can follow faces only once they're found.
  useEffect(() => {
    if (item?.inspection && !item.people && !item.detecting && f.anchor === "faces") void detectFaces(item.id);
  }, [item?.id, item?.inspection, item?.people, item?.detecting, f.anchor, detectFaces]);

  const change = (next: FrameSettings, label: string) => setEdit({ frame: tidy(next) }, label);
  const placement = useMemo(() => (info ? resolve(f, info.width, info.height, frameFaces(item), item?.focus ?? null) : null), [f, info, item]);
  const leave = () => {
    const back = useInspectorTab.getState().back;
    setTab(back === "frame" ? "convert" : back);
  };
  const cancel = () => {
    const snap = snapshot.current;
    if (snap && item && snap.id === item.id) restoreFrame(item.id, snap.own, snap.fallback);
    leave();
  };

  // Keys while the tab is open. Captured first so arrows nudge the crop instead of moving
  // through the queue, and Esc cancels the crop rather than a running batch.
  const live = useRef({ f, placement, change, cancel, leave, item });
  live.current = { f, placement, change, cancel, leave, item };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      if (target.closest("input, textarea, select, [contenteditable=true]")) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (document.querySelector("[role=dialog]")) return;
      const { f, placement, change, cancel, leave, item } = live.current;
      const key = e.key.toLowerCase();
      const stop = () => {
        e.preventDefault();
        e.stopPropagation();
      };
      if (e.key === "Escape") {
        stop();
        cancel();
      } else if (e.key === "Enter" && !target.closest("button, [role=radio], [role=slider]")) {
        stop();
        leave();
      } else if (key === "r") {
        stop();
        change(turnFrame(f, !e.shiftKey), e.shiftKey ? "Turn left" : "Turn right");
      } else if (key === "x") {
        stop();
        if (f.aspect) change({ ...f, aspect: [f.aspect[1], f.aspect[0]], crop: null }, "Swap crop shape");
      } else if (e.key.startsWith("Arrow") && placement && item && !fills(f) && !target.closest("[role=radio], [role=slider], [role=tab]")) {
        stop();
        const step = e.shiftKey ? 10 : 1;
        const [dx, dy] = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key] ?? [0, 0];
        const [tw, th] = placement.turned;
        const canvas = new FrameCanvas(tw, th, placement.angle);
        const r = placement.rect;
        const [x, y, w, h] = canvas.toward(r, [r[0] + dx, r[1] + dy, r[2], r[3]]);
        useWorkspaceStore.getState().setOwnFrame(item.id, { ...f, crop: { x: x / tw, y: y / th, w: w / tw, h: h / th } }, "Move crop");
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  if (!item || !info) return <p className="field-hint details-empty">Select a photo to crop, turn or straighten it.</p>;

  const animated = item.warnings.some((w) => w.kind === "frameAnimation");
  const shapeOf = (a: (typeof ASPECTS)[number]) =>
    a.free ? "free" : a.aspect ? `${Math.max(...a.aspect)}:${Math.min(...a.aspect)}` : "original";
  const current = f.free ? "free" : f.aspect ? `${Math.max(...f.aspect)}:${Math.min(...f.aspect)}` : "original";
  // Shapes follow the crop's orientation (or the turned photo's, before one is chosen).
  const turnedPortrait = (f.quarter % 2 === 1 ? info.width > info.height : info.height > info.width);
  const portrait = f.aspect && f.aspect[0] !== f.aspect[1] ? f.aspect[1] > f.aspect[0] : turnedPortrait;
  const oriented = ([p, q]: [number, number]): [number, number] => (portrait ? [Math.min(p, q), Math.max(p, q)] : [Math.max(p, q), Math.min(p, q)]);
  const chooseShape = (a: (typeof ASPECTS)[number]) => {
    const label = `Crop ${a.aspect ? oriented(a.aspect).join(":") : a.label.toLowerCase()}`;
    if (a.free) change({ ...f, aspect: null, free: true }, label);
    else if (!a.aspect) change({ ...f, aspect: null, free: false, crop: null }, label);
    else change({ ...f, aspect: oriented(a.aspect), free: false, crop: null }, label);
  };
  const warnings = item.warnings.filter((w) => FRAME_KINDS.has(w.kind) && w.kind !== "framed");

  return (
    <>
      <EditScope kind="frame" />

      {animated && (
        <p className="warning warning-warn">
          <span>Animations keep their framing when saved as animations. Choose a still format to crop this one.</span>
        </p>
      )}

      <section className="setting-section" aria-label="Crop">
        <p className="field-label">Crop</p>
        <div className="chip-group" role="radiogroup" aria-label="Crop shape">
          {ASPECTS.map((a) => {
            const id = shapeOf(a);
            const on = id === current;
            return (
              <button
                key={a.label}
                type="button"
                role="radio"
                aria-checked={on}
                className={`chip${on ? " is-active" : ""}`}
                onClick={() => chooseShape(a)}
              >
                {a.aspect ? oriented(a.aspect).join(":") : a.label}
              </button>
            );
          })}
          <button
            type="button"
            className="chip chip-icon"
            aria-label="Swap the crop between landscape and portrait (X)"
            title="Swap landscape and portrait (X)"
            disabled={!f.aspect || f.aspect[0] === f.aspect[1]}
            onClick={() => f.aspect && change({ ...f, aspect: [f.aspect[1], f.aspect[0]], crop: null }, "Swap crop shape")}
          >
            <ArrowLeftRight size={14} aria-hidden="true" />
          </button>
        </div>
        {f.aspect && (
          <>
            <p className="field-label" id="fill-label">
              When the photo doesn't fit
            </p>
            <div className="chip-group" role="radiogroup" aria-labelledby="fill-label">
              {FILLS.map((o) => {
                const on = (f.fill?.mode ?? "crop") === o.id;
                return (
                  <button
                    key={o.id}
                    type="button"
                    role="radio"
                    aria-checked={on}
                    title={o.hint}
                    className={`chip${on ? " is-active" : ""}`}
                    onClick={() => change({ ...f, crop: null, fill: o.fill(f.fill) }, o.label === "Crop" ? "Crop to fit" : `Fill with ${o.label.toLowerCase()}`)}
                  >
                    {o.label}
                  </button>
                );
              })}
              {f.fill?.mode === "color" && (
                <input
                  type="color"
                  className="fill-color"
                  aria-label="Fill colour"
                  value={toHex(f.fill.color)}
                  onChange={(e) => change({ ...f, fill: { mode: "color", color: fromHex(e.target.value) } }, "Fill colour")}
                />
              )}
            </div>
          </>
        )}
        {!fills(f) && (
          <Toggle
            checked={f.anchor === "faces"}
            onChange={(on) => change({ ...f, anchor: on ? "faces" : "center" }, on ? "Keep the subject in frame" : "Center the crop")}
            label="Keep the subject in the frame"
          />
        )}
        <p className="field-hint">
          {fills(f)
            ? "The whole photo is kept; the rest of the shape is filled. Nothing is made up."
            : f.crop
              ? "Placed by hand. Choose a shape again to place it automatically."
              : f.anchor === "faces"
                ? hasOwn(item, "frame")
                  ? item.people?.length
                    ? "Centered on the people in this photo."
                    : item.focus
                      ? "Centered on what stands out in this photo."
                      : "Centered."
                  : "Each photo is cropped around its own people, or else what stands out."
                : "Centered."}
          {!fills(f) && " Drag the box or its corners on the photo."}
        </p>
      </section>

      {/* Worded buttons: icon-only, turning looked like Reset and the mirror icons said little. */}
      <section className="setting-section" aria-label="Turn and mirror">
        <p className="field-label" id="turn-label">
          Turn
        </p>
        <div className="labeled-row" role="group" aria-labelledby="turn-label">
          <button type="button" className="labeled-tool" title="Turn left a quarter (Shift+R)" aria-keyshortcuts="Shift+R" onClick={() => change(turnFrame(f, false), "Turn left")}>
            <RotateCcwSquare size={16} aria-hidden="true" />
            Left
          </button>
          <button type="button" className="labeled-tool" title="Turn right a quarter (R)" aria-keyshortcuts="R" onClick={() => change(turnFrame(f), "Turn right")}>
            <RotateCwSquare size={16} aria-hidden="true" />
            Right
          </button>
        </div>
        <p className="field-label" id="mirror-label">
          Mirror
        </p>
        <div className="labeled-row" role="group" aria-labelledby="mirror-label">
          <button
            type="button"
            className={`labeled-tool${f.flipH ? " is-active" : ""}`}
            aria-pressed={f.flipH}
            title="Mirror left to right"
            onClick={() => change(flipFrame(f, true), "Mirror")}
          >
            <FlipHorizontal2 size={16} aria-hidden="true" />
            Left to right
          </button>
          <button
            type="button"
            className={`labeled-tool${f.flipV ? " is-active" : ""}`}
            aria-pressed={f.flipV}
            title="Flip upside down"
            onClick={() => change(flipFrame(f, false), "Flip")}
          >
            <FlipVertical2 size={16} aria-hidden="true" />
            Upside down
          </button>
        </div>
      </section>

      <section
        className="setting-section"
        aria-label="Straighten"
        onPointerDown={() => useFrameUi.setState({ straightening: true })}
        onPointerUp={() => useFrameUi.setState({ straightening: false })}
        onPointerCancel={() => useFrameUi.setState({ straightening: false })}
      >
        <Control
          label="Straighten"
          value={Math.round(f.angle * 10) / 10}
          base={0}
          min={-45}
          max={45}
          step={0.1}
          format={(v) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}°`}
          hint="Turns the picture slightly; the crop shrinks to stay inside it."
          onChange={(angle) => change({ ...f, angle }, "Straighten")}
        />
      </section>

      <section className="setting-section" aria-label="Result">
        {placement && (
          <p className="field-hint frame-result">
            Saves at {placement.out[0]} × {placement.out[1]}
            {placement.cutFaces > 0 ? ` · the crop cuts ${placement.cutFaces === 1 ? "a face" : `${placement.cutFaces} faces`}` : ""}
          </p>
        )}
        {warnings.map((w: Warning) => (
          <p key={w.kind} className={`warning warning-${w.severity}`}>
            <span>
              {w.message}
              {w.kind === "cropSmall" && (
                <>
                  {" "}
                  <button type="button" className="inline-action" onClick={fix.run}>
                    {fix.label}
                  </button>
                </>
              )}
            </span>
          </p>
        ))}
        <div className="frame-actions">
          <button type="button" className="text-button" disabled={!frame} onClick={() => change(NO_FRAME, "Reset framing")}>
            <RotateCcw size={14} aria-hidden="true" />
            Reset
          </button>
          <span className="frame-actions-gap" />
          <button type="button" className="text-button" onClick={cancel}>
            <X size={14} aria-hidden="true" />
            Cancel <kbd>Esc</kbd>
          </button>
          <button type="button" className="text-button" onClick={leave}>
            <Check size={14} aria-hidden="true" />
            Done <kbd>Enter</kbd>
          </button>
        </div>
        <p className="field-hint">
          <kbd>R</kbd> turns · <kbd>X</kbd> swaps the shape · arrows move the crop (<kbd>Shift</kbd> for 10 px)
        </p>
      </section>
    </>
  );
}

type Handle = "move" | "n" | "s" | "e" | "w" | "nw" | "ne" | "sw" | "se";
const HANDLES: Exclude<Handle, "move">[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/**
 * The crop on the photo while the Frame tab is open: the outside dimmed, square handles, thirds
 * while dragging and a fine grid while straightening. Dragging updates only this layer; the crop
 * is saved when the pointer lifts.
 */
export function CropOverlay({
  geo,
  placement,
  lock,
  onCommit,
}: {
  geo: ViewerGeometry;
  placement: Placement;
  /** Width / height to hold, or null for a free crop. */
  lock: number | null;
  onCommit: (rect: Rect) => void;
}) {
  const rx = useMotionValue(placement.rect[0]);
  const ry = useMotionValue(placement.rect[1]);
  const rw = useMotionValue(placement.rect[2]);
  const rh = useMotionValue(placement.rect[3]);
  const dragging = useFrameUi((s) => s.dragging);
  const straightening = useFrameUi((s) => s.straightening);
  const drag = useRef<{ id: number; handle: Handle; px: number; py: number; start: Rect } | null>(null);

  // Follow the settings, except mid-drag. A new shape or an automatic placement glides there;
  // a turn or straightening (the photo itself moves) jumps.
  const reduced = useReducedMotion();
  const was = useRef<{ turned: [number, number]; angle: number } | null>(null);
  useEffect(() => {
    if (drag.current) return;
    const prev = was.current;
    was.current = { turned: placement.turned, angle: placement.angle };
    const glide =
      !reduced &&
      !useFrameUi.getState().straightening &&
      prev !== null &&
      prev.turned[0] === placement.turned[0] &&
      prev.turned[1] === placement.turned[1] &&
      prev.angle === placement.angle;
    const values = [rx, ry, rw, rh];
    if (!glide) {
      values.forEach((v, i) => {
        v.stop();
        v.set(placement.rect[i]);
      });
      return;
    }
    const runs = values.map((v, i) => animate(v, placement.rect[i], springs.smooth));
    return () => runs.forEach((r) => r.stop());
  }, [placement, rx, ry, rw, rh, reduced]);

  const left = useTransform(() => geo.x.get() + rx.get() * geo.scale.get());
  const top = useTransform(() => geo.y.get() + ry.get() * geo.scale.get());
  const width = useTransform(() => rw.get() * geo.scale.get());
  const height = useTransform(() => rh.get() * geo.scale.get());

  const canvas = useMemo(() => new FrameCanvas(placement.turned[0], placement.turned[1], placement.angle), [placement.turned, placement.angle]);

  const onDown = (handle: Handle) => (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    for (const v of [rx, ry, rw, rh]) v.stop();
    drag.current = { id: e.pointerId, handle, px: e.clientX, py: e.clientY, start: [rx.get(), ry.get(), rw.get(), rh.get()] };
    useFrameUi.setState({ dragging: true });
  };
  const onMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const s = geo.scale.get();
    const dx = (e.clientX - d.px) / s;
    const dy = (e.clientY - d.py) / s;
    let [x0, y0, w, h] = d.start;
    let x1 = x0 + w;
    let y1 = y0 + h;
    const hd = d.handle;
    if (hd === "move") {
      x0 += dx;
      x1 += dx;
      y0 += dy;
      y1 += dy;
    } else {
      const min = Math.max(8, 32 / s);
      if (hd.includes("w")) x0 = Math.min(x0 + dx, x1 - min);
      if (hd.includes("e")) x1 = Math.max(x1 + dx, x0 + min);
      if (hd.includes("n")) y0 = Math.min(y0 + dy, y1 - min);
      if (hd.includes("s")) y1 = Math.max(y1 + dy, y0 + min);
      if (lock) {
        let nw = x1 - x0;
        let nh = y1 - y0;
        if (hd === "n" || hd === "s") nw = nh * lock;
        else if (hd === "e" || hd === "w") nh = nw / lock;
        else if (nw / lock > nh) nh = nw / lock;
        else nw = nh * lock;
        // Hold the opposite side (or the middle, for an edge handle's other axis).
        if (hd.includes("w")) x0 = x1 - nw;
        else if (hd.includes("e")) x1 = x0 + nw;
        else {
          const cx = (x0 + x1) / 2;
          x0 = cx - nw / 2;
          x1 = cx + nw / 2;
        }
        if (hd.includes("n")) y0 = y1 - nh;
        else if (hd.includes("s")) y1 = y0 + nh;
        else {
          const cy = (y0 + y1) / 2;
          y0 = cy - nh / 2;
          y1 = cy + nh / 2;
        }
      }
    }
    const prev: Rect = [rx.get(), ry.get(), rw.get(), rh.get()];
    const [x, y, nw, nh] = canvas.toward(prev, [x0, y0, x1 - x0, y1 - y0]);
    rx.set(x);
    ry.set(y);
    rw.set(nw);
    rh.set(nh);
  };
  const onUp = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    drag.current = null;
    useFrameUi.setState({ dragging: false });
    const rect: Rect = [rx.get(), ry.get(), rw.get(), rh.get()];
    if (rect.some((v, i) => Math.abs(v - d.start[i]) > 1e-6)) onCommit(rect);
  };

  return (
    <div className="crop-layer">
      <motion.div
        className={`crop-box${dragging ? " is-dragging" : ""}${straightening ? " is-straightening" : ""}`}
        style={{ left, top, width, height }}
        onPointerDown={onDown("move")}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
        onDoubleClick={(e) => e.stopPropagation()}
        aria-hidden="true"
      >
        <span className="crop-grid crop-thirds" />
        <span className="crop-grid crop-fine" />
        {HANDLES.map((h) => (
          <span
            key={h}
            className={`crop-handle crop-handle-${h}`}
            onPointerDown={onDown(h)}
            onPointerMove={onMove}
            onPointerUp={onUp}
            onPointerCancel={onUp}
          />
        ))}
      </motion.div>
    </div>
  );
}

/** What dragging the crop saves: this photo's own crop, in fractions of the turned image. */
export function commitCrop(item: QueueItem, f: FrameSettings, placement: Placement, rect: Rect, lock: number | null) {
  const [tw, th] = placement.turned;
  const s = useWorkspaceStore.getState();
  const first = !hasOwn(item, "frame");
  s.setOwnFrame(item.id, { ...f, free: lock === null ? true : f.free, crop: { x: rect[0] / tw, y: rect[1] / th, w: rect[2] / tw, h: rect[3] / th } });
  if (first && s.items.length > 1) s.notify(`This crop is for ${item.name} only; the other photos keep theirs.`);
}

/** The shape the crop holds while dragging: the chosen one, the photo's own, or none (free). */
export function cropLock(f: FrameSettings, placement: Placement): number | null {
  if (f.aspect) return f.aspect[0] / f.aspect[1];
  if (f.free) return null;
  return f.crop ? placement.rect[2] / placement.rect[3] : placement.turned[0] / placement.turned[1];
}

