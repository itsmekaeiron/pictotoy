// Skin retouching: who to retouch (detected faces, chosen or drawn on the photo) and how.
import { motion, useTransform, type MotionValue } from "motion/react";
import { Check, Loader2, Plus, ScanFace, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Toggle } from "./controls";
import { EditScope } from "./EditScope";
import { applyTo, invert, type Affine } from "./frame";
import { useInspectorTab } from "./inspector";
import { ipc, type RetouchSettings, type Subject } from "./ipc";
import { ChipGroup, Control } from "./LookStudio";
import { editsInView, useWorkspaceStore, type Person, type QueueItem } from "./store";

type StyleId = "natural" | "soft" | "glass" | "custom";

export const RETOUCH_STYLES: { id: Exclude<StyleId, "custom">; label: string; hint: string; settings: RetouchSettings }[] = [
  {
    id: "natural",
    label: "Natural",
    hint: "Clears blemishes and evens tone; skin texture stays",
    settings: { smooth: 45, texture: 70, even: 35, brighten: 10, glow: 15, warmth: 0 },
  },
  {
    id: "soft",
    label: "Soft",
    hint: "Smoother and a little brighter, still with pores",
    settings: { smooth: 60, texture: 55, even: 45, brighten: 20, glow: 20, warmth: 0 },
  },
  {
    id: "glass",
    label: "Glass skin",
    hint: "Clear, even and dewy, with a soft glow on the high points",
    settings: { smooth: 70, texture: 60, even: 55, brighten: 25, glow: 60, warmth: 0 },
  },
];

const sameSettings = (a: RetouchSettings, b: RetouchSettings) =>
  a.smooth === b.smooth && a.texture === b.texture && a.even === b.even && a.brighten === b.brighten && a.glow === b.glow && a.warmth === b.warmth;

function styleOf(s: RetouchSettings): StyleId {
  return RETOUCH_STYLES.find((st) => sameSettings(st.settings, s))?.id ?? "custom";
}

export function retouchLabel(s: RetouchSettings) {
  const id = styleOf(s);
  return id === "custom" ? "Custom retouch" : `${RETOUCH_STYLES.find((st) => st.id === id)!.label} retouch`;
}

const plain = (v: number) => String(v);
const signed = (v: number) => (v > 0 ? `+${v}` : String(v));

/** A larger preview of each photo, for the face thumbnails (object URLs, the last few photos). */
const facePreviewCache = new Map<string, Promise<string>>();

function useFacePreview(path: string | null) {
  const [url, setUrl] = useState<string | null>(null);
  useEffect(() => {
    if (!path) return setUrl(null);
    let request = facePreviewCache.get(path);
    if (!request) {
      request = ipc.preview(path, 1600);
      facePreviewCache.set(path, request);
      request.catch(() => facePreviewCache.delete(path));
      if (facePreviewCache.size > 4) {
        const [oldest, old] = facePreviewCache.entries().next().value!;
        facePreviewCache.delete(oldest);
        void old.then((u) => URL.revokeObjectURL(u), () => {});
      }
    }
    let live = true;
    setUrl(null);
    request.then(
      (u) => live && setUrl(u),
      () => live && setUrl(null),
    );
    return () => {
      live = false;
    };
  }, [path]);
  return url;
}

const THUMB = 52;

/** Crops the face out of the photo preview with CSS (the preview keeps the photo's shape). */
function faceCrop(url: string | null, s: Subject, w: number, h: number): React.CSSProperties {
  if (!url) return {};
  const side = Math.max(s.width, s.height) * 1.35;
  const x0 = s.x + s.width / 2 - side / 2;
  const y0 = s.y + s.height / 2 - side / 2;
  const k = THUMB / side;
  return {
    backgroundImage: `url(${url})`,
    backgroundSize: `${w * k}px ${h * k}px`,
    backgroundPosition: `${-x0 * k}px ${-y0 * k}px`,
  };
}

export function RetouchPanel() {
  const retouch = useWorkspaceStore((s) => editsInView(s).retouch);
  const selected = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const updateSettings = useWorkspaceStore((s) => s.setEdit);
  const detectFaces = useWorkspaceStore((s) => s.detectFaces);
  const last = useRef<RetouchSettings>(RETOUCH_STYLES[0].settings);
  if (retouch) last.current = retouch;

  const path = selected?.inspection ? selected.path : null;
  // Look for faces as soon as the panel shows a photo, so the choice is ready when retouching is turned on.
  useEffect(() => {
    if (selected?.inspection && !selected.people && !selected.detecting) void detectFaces(selected.id);
  }, [selected?.id, selected?.inspection, selected?.people, selected?.detecting, detectFaces]);

  const set = (patch: Partial<RetouchSettings>) => retouch && updateSettings({ retouch: { ...retouch, ...patch } }, "Adjust retouch");
  const style = retouch ? styleOf(retouch) : null;
  const unsupported = selected?.warnings.find((w) => w.kind === "retouchHdr" || w.kind === "retouchAnimated");

  return (
    <div className="retouch-panel">
      <EditScope kind="retouch" />
      <section className="setting-section">
        <div className="retouch-head">
          <span className="retouch-mark" aria-hidden="true">
            <ScanFace size={18} />
          </span>
          <div>
            <p className="look-current-name">Skin retouch</p>
            <p className="look-current-meaning">Finds faces and retouches only their skin. Eyes, brows, lips and hair stay sharp.</p>
          </div>
        </div>
        <Toggle
          label="Retouch skin"
          checked={retouch !== null}
          onChange={(on) => updateSettings({ retouch: on ? last.current : null }, on ? "Retouch on" : "Retouch off")}
        />
        {unsupported && retouch && <p className="field-hint status-warn">{unsupported.message}</p>}
      </section>

      <People item={selected} path={path} />

      {retouch && (
        <section className="setting-section" aria-label="Retouch style">
          <p className="field-label">Style</p>
          <ChipGroup
            label="Retouch style"
            options={[
              ...RETOUCH_STYLES.map((s) => ({ value: s.id as StyleId, label: s.label, hint: s.hint })),
              ...(style === "custom" ? [{ value: "custom" as StyleId, label: "Custom", hint: "Your own settings" }] : []),
            ]}
            value={style ?? "natural"}
            onChange={(id) => {
              const st = RETOUCH_STYLES.find((s) => s.id === id);
              if (st) updateSettings({ retouch: st.settings }, `Retouch: ${st.label}`);
            }}
          />
          <div className="retouch-controls">
            <Control
              label="Smooth skin"
              value={retouch.smooth}
              base={0}
              min={0}
              max={100}
              format={plain}
              hint="Softens blemishes, bumps and uneven texture"
              onChange={(smooth) => set({ smooth })}
            />
            <Control
              label="Keep texture"
              value={retouch.texture}
              base={70}
              min={0}
              max={100}
              format={plain}
              hint="How much of the fine texture (pores) stays under the smoothing, so skin still looks like skin"
              onChange={(texture) => set({ texture })}
            />
            <Control
              label="Even tone"
              value={retouch.even}
              base={0}
              min={0}
              max={100}
              format={plain}
              hint="Evens out redness, blotches and dark patches"
              onChange={(even) => set({ even })}
            />
            <Control
              label="Brighten"
              value={retouch.brighten}
              base={0}
              min={0}
              max={100}
              format={plain}
              hint="Lifts and clears the skin, more in the midtones than in highlights"
              onChange={(brighten) => set({ brighten })}
            />
            <Control
              label="Glow"
              value={retouch.glow}
              base={0}
              min={0}
              max={100}
              format={plain}
              hint="A soft, dewy sheen on the cheeks, nose and forehead: glass skin"
              onChange={(glow) => set({ glow })}
            />
            <Control
              label="Warmth"
              value={retouch.warmth}
              base={0}
              min={-50}
              max={50}
              format={signed}
              track="linear-gradient(to right, #b9c8e6, #e8d2c2 50%, #e9b98f)"
              hint="Cooler (pinker) or warmer (more golden) skin"
              onChange={(warmth) => set({ warmth })}
            />
          </div>
          <p className="field-hint">Double-click a slider to reset it. Retouching is applied before the look.</p>
        </section>
      )}
    </div>
  );
}

function People({ item, path }: { item: QueueItem | null; path: string | null }) {
  const choosePerson = useWorkspaceStore((s) => s.choosePerson);
  const removePerson = useWorkspaceStore((s) => s.removePerson);
  const drawing = useInspectorTab((s) => s.drawing);
  const setDrawing = useInspectorTab((s) => s.setDrawing);
  const preview = useFacePreview(path);
  const info = item?.inspection?.info;

  if (!item || !info) {
    return (
      <section className="setting-section">
        <p className="field-label">People</p>
        <p className="field-hint">Select a photo to choose who to retouch.</p>
      </section>
    );
  }
  const people = item.people ?? [];
  const chosen = people.filter((p) => p.on).length;

  return (
    <section className="setting-section" aria-label="People">
      <div className="setting-row">
        <p className="field-label">People</p>
        {people.length > 1 && (
          <div className="people-all">
            <button type="button" className="text-button" disabled={chosen === people.length} onClick={() => choosePerson(item.id, null, true)}>
              All
            </button>
            <button type="button" className="text-button" disabled={chosen === 0} onClick={() => choosePerson(item.id, null, false)}>
              None
            </button>
          </div>
        )}
      </div>
      {item.detecting && !item.people ? (
        <p className="field-hint people-status">
          <Loader2 size={13} className="spin" aria-hidden="true" /> Looking for faces…
        </p>
      ) : (
        <>
          {people.length > 0 ? (
            <ul className="people-grid">
              {people.map((p, i) => (
                <PersonTile
                  key={`${p.subject.x},${p.subject.y},${p.subject.width}`}
                  person={p}
                  index={i}
                  style={faceCrop(preview, p.subject, info.width, info.height)}
                  onToggle={() => choosePerson(item.id, i, !p.on)}
                  onRemove={p.drawn ? () => removePerson(item.id, i) : undefined}
                />
              ))}
            </ul>
          ) : (
            <p className="field-hint">No faces found in this photo. Draw a box around one to retouch it.</p>
          )}
          <p className="field-hint">
            {people.length > 0 && `${chosen} of ${people.length} ${people.length === 1 ? "person" : "people"} chosen. Click a face here or on the photo to include or leave it out. `}
          </p>
        </>
      )}
      <button
        type="button"
        className={`text-button add-person${drawing ? " is-active" : ""}`}
        aria-pressed={drawing}
        disabled={!item.people}
        onClick={() => setDrawing(!drawing)}
      >
        {drawing ? <X size={15} aria-hidden="true" /> : <Plus size={15} aria-hidden="true" />}
        {drawing ? "Cancel drawing" : "Add a face"}
      </button>
      {drawing && <p className="field-hint">Drag a box around the face on the photo. Esc cancels.</p>}
    </section>
  );
}

function PersonTile({
  person,
  index,
  style,
  onToggle,
  onRemove,
}: {
  person: Person;
  index: number;
  style: React.CSSProperties;
  onToggle: () => void;
  onRemove?: () => void;
}) {
  const name = `Person ${index + 1}${person.drawn ? " (added)" : ""}`;
  return (
    <li className={`person${person.on ? " is-on" : ""}`}>
      <button type="button" className="person-face" style={style} role="checkbox" aria-checked={person.on} aria-label={name} title={name} onClick={onToggle}>
        <span className="person-number">{index + 1}</span>
        <span className="person-check" aria-hidden="true">
          <Check size={11} />
        </span>
      </button>
      {onRemove && (
        <button type="button" className="person-remove" aria-label={`Remove ${name}`} title="Remove" onClick={onRemove}>
          <X size={11} aria-hidden="true" />
        </button>
      )}
    </li>
  );
}

// ---- On the photo.

export type ViewerGeometry = { x: MotionValue<number>; y: MotionValue<number>; scale: MotionValue<number> };

/**
 * The people on the photo: a box per face (click to include or leave out), and, while adding a
 * face, a layer to drag a new box on. `map` takes source pixels to the viewer's content (through
 * any crop, turn or straightening).
 */
export function FaceOverlay({ geo, item, map }: { geo: ViewerGeometry; item: QueueItem; map: Affine }) {
  const choosePerson = useWorkspaceStore((s) => s.choosePerson);
  const addPerson = useWorkspaceStore((s) => s.addPerson);
  const drawing = useInspectorTab((s) => s.drawing);
  const setDrawing = useInspectorTab((s) => s.setDrawing);
  const layer = useRef<HTMLDivElement>(null);
  const [draft, setDraft] = useState<{ x0: number; y0: number; x1: number; y1: number; id: number } | null>(null);

  useEffect(() => {
    if (!drawing) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setDrawing(false);
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [drawing, setDrawing]);

  // Screen → source pixels.
  const toSource = (e: React.PointerEvent) => {
    const rect = layer.current!.getBoundingClientRect();
    const s = geo.scale.get();
    const [x, y] = applyTo(invert(map), (e.clientX - rect.left - geo.x.get()) / s, (e.clientY - rect.top - geo.y.get()) / s);
    return { x, y };
  };
  const k = Math.hypot(map[0], map[1]);
  const info = item.inspection?.info;
  const clampX = (v: number) => Math.min(Math.max(v, 0), info?.width ?? v);
  const clampY = (v: number) => Math.min(Math.max(v, 0), info?.height ?? v);

  const onDown = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    const p = toSource(e);
    setDraft({ x0: clampX(p.x), y0: clampY(p.y), x1: clampX(p.x), y1: clampY(p.y), id: e.pointerId });
  };
  const onMove = (e: React.PointerEvent) => {
    if (!draft || draft.id !== e.pointerId) return;
    const p = toSource(e);
    setDraft({ ...draft, x1: clampX(p.x), y1: clampY(p.y) });
  };
  const onUp = (e: React.PointerEvent) => {
    if (!draft || draft.id !== e.pointerId) return;
    setDraft(null);
    const width = Math.abs(draft.x1 - draft.x0);
    const height = Math.abs(draft.y1 - draft.y0);
    // Ignore clicks and slips: a face box is at least 12 screen pixels.
    if (Math.min(width, height) * geo.scale.get() * k < 12) return;
    addPerson(item.id, { x: Math.min(draft.x0, draft.x1), y: Math.min(draft.y0, draft.y1), width, height, landmarks: null, score: 1 });
    setDrawing(false);
  };

  return (
    <div
      ref={layer}
      className={`face-layer${drawing ? " is-drawing" : ""}`}
      onPointerDown={drawing ? onDown : undefined}
      onPointerMove={drawing ? onMove : undefined}
      onPointerUp={drawing ? onUp : undefined}
      onPointerCancel={drawing ? () => setDraft(null) : undefined}
    >
      {(item.people ?? []).map((p, i) => (
        <FaceBox
          key={`${p.subject.x},${p.subject.y},${p.subject.width}`}
          geo={geo}
          map={map}
          box={p.subject}
          label={String(i + 1)}
          on={p.on}
          interactive={!drawing}
          onToggle={() => choosePerson(item.id, i, !p.on)}
        />
      ))}
      {draft && (
        <FaceBox
          geo={geo}
          map={map}
          box={{ x: Math.min(draft.x0, draft.x1), y: Math.min(draft.y0, draft.y1), width: Math.abs(draft.x1 - draft.x0), height: Math.abs(draft.y1 - draft.y0) }}
          label="+"
          on
          interactive={false}
        />
      )}
    </div>
  );
}

function FaceBox({
  geo,
  map,
  box,
  label,
  on,
  interactive,
  onToggle,
}: {
  geo: ViewerGeometry;
  map: Affine;
  box: Subject;
  label: string;
  on: boolean;
  interactive: boolean;
  onToggle?: () => void;
}) {
  // The face's box as it lands on the content (its bounds, when straightened).
  const corners = [
    applyTo(map, box.x, box.y),
    applyTo(map, box.x + box.width, box.y),
    applyTo(map, box.x, box.y + box.height),
    applyTo(map, box.x + box.width, box.y + box.height),
  ];
  const bx = Math.min(...corners.map((c) => c[0]));
  const by = Math.min(...corners.map((c) => c[1]));
  const bw = Math.max(...corners.map((c) => c[0])) - bx;
  const bh = Math.max(...corners.map((c) => c[1])) - by;
  const left = useTransform(() => geo.x.get() + bx * geo.scale.get());
  const top = useTransform(() => geo.y.get() + by * geo.scale.get());
  const width = useTransform(() => bw * geo.scale.get());
  const height = useTransform(() => bh * geo.scale.get());
  const name = `Person ${label}`;
  return (
    <motion.button
      type="button"
      className={`face-box${on ? " is-on" : ""}`}
      style={{ left, top, width, height, pointerEvents: interactive ? "auto" : "none" }}
      tabIndex={interactive ? 0 : -1}
      role="checkbox"
      aria-checked={on}
      aria-label={`${name}: ${on ? "retouched" : "left out"}`}
      title={on ? `${name}: retouched. Click to leave out` : `${name}: left out. Click to retouch`}
      onPointerDown={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onClick={onToggle}
    >
      <span className="face-box-label">{label}</span>
    </motion.button>
  );
}
