// The Look panel: pick a look, set its strength, and take it apart. Every look is a recipe of
// plain controls (light, color, toning, selective color); editing one shows live in the viewer.
import { ChevronRight, ImageOff, Pencil, Plus, RotateCcw, X } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Segmented } from "./controls";
import { EditScope } from "./EditScope";
import { ipc, type BandRecipe, type LookId, type LookSettings, type Recipe } from "./ipc";
import { perf } from "./perf";
import { CUSTOM_LOOK, EMPTY_BAND, HUE_TRACK, LOOKS, SEASONS, hueColor, hueName, lookById, type Look, type SeasonId } from "./looks";
import { editsInView, useWorkspaceStore } from "./store";
import { gpuCheckNow, gpuUsable, loadLut } from "./viewer/lutCache";

// ---- Data.

let recipesRequest: Promise<Recipe[]> | null = null;

/** Every look's recipe (LOOKS in order, then Custom), fetched once. */
function useRecipes() {
  const [recipes, setRecipes] = useState<Recipe[] | null>(null);
  useEffect(() => {
    let live = true;
    recipesRequest ??= ipc.lookRecipes().catch((e) => {
      recipesRequest = null;
      throw e;
    });
    recipesRequest.then(
      (r) => live && setRecipes(r),
      () => {},
    );
    return () => {
      live = false;
    };
  }, []);
  return recipes;
}

function baseRecipe(recipes: Recipe[], id: LookId) {
  return id === "custom" ? recipes[LOOKS.length] : recipes[LOOKS.findIndex((l) => l.id === id)];
}

const sameRecipe = (a: Recipe, b: Recipe) => JSON.stringify(a) === JSON.stringify(b);

/** Look previews per image path (object URLs), kept for the last few images. */
const lookPreviewCache = new Map<string, string[]>();
const LOOK_PREVIEW_EDGE = 280;

export function useLookPreviews(path: string | null) {
  const [urls, setUrls] = useState<string[] | null>(() => (path && lookPreviewCache.get(path)) || null);
  useEffect(() => {
    if (!path) return setUrls(null);
    const done = perf.start("lookGrid");
    const cached = lookPreviewCache.get(path);
    if (cached) {
      done();
      return setUrls(cached);
    }
    let live = true;
    setUrls(null);
    ipc.lookPreviews(path, LOOK_PREVIEW_EDGE).then(
      (next) => {
        if (live) done();
        lookPreviewCache.set(path, next);
        if (lookPreviewCache.size > 6) {
          const [oldest, old] = lookPreviewCache.entries().next().value!;
          lookPreviewCache.delete(oldest);
          old.forEach((u) => URL.revokeObjectURL(u));
        }
        if (live) setUrls(next);
      },
      () => live && setUrls(null),
    );
    return () => {
      live = false;
    };
  }, [path]);
  return urls;
}

/** The look's name as the user sees it, marking an edited look. */
export function lookLabel(look: LookSettings) {
  const name = lookById(look.id).name;
  return look.recipe && look.id !== "custom" ? `${name} (adjusted)` : name;
}

// ---- The panel.

export function LookPanel() {
  const look = useWorkspaceStore((s) => editsInView(s).look);
  const selected = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const updateSettings = useWorkspaceStore((s) => s.setEdit);
  const notify = useWorkspaceStore((s) => s.notify);
  const recipes = useRecipes();
  const previews = useLookPreviews(selected?.inspection ? selected.path : null);
  const [mode, setMode] = useState<"browse" | "adjust">("browse");
  const lastStrength = useRef(100);
  if (look) lastStrength.current = look.strength || lastStrength.current;
  const hdr = selected?.warnings.some((w) => w.kind === "lookHdr") ?? false;
  const current = look ? lookById(look.id) : null;

  const choose = (id: LookId | null) => {
    if ((look?.id ?? null) === id && !(id === "custom" && look?.recipe)) return;
    const previous = look;
    updateSettings({ look: id ? { id, strength: look?.strength || lastStrength.current, recipe: null } : null }, id ? `Look: ${lookById(id).name}` : "No look");
    if (previous?.recipe && previous.id !== id) {
      notify(`Your changes to ${lookById(previous.id).name} were replaced.`, {
        label: "Undo",
        run: () => useWorkspaceStore.getState().undo(),
      });
    }
  };

  // Pointing at a look starts baking its table for the GPU preview, so it's ready by the click.
  const color = !(selected?.inspection?.info.grayscale ?? false);
  const prefetch = (id: LookId) => {
    if (hdr || !gpuUsable(gpuCheckNow())) return;
    void loadLut({ id, strength: 100, recipe: null }, color).catch(() => {});
  };

  const thumbOf = (l: Look | null) => {
    if (!previews) return null;
    if (!l || l.id === "custom") return previews[0];
    return previews[LOOKS.indexOf(l) + 1] ?? null;
  };

  return (
    <div className="look-panel">
      <EditScope kind="look" />
      <section className="setting-section look-current" aria-label="Current look">
        <div className="look-current-row">
          <span className="look-current-thumb" style={thumbOf(current) ? undefined : swatchStyle(current ?? CUSTOM_LOOK)}>
            {thumbOf(current) && <img src={thumbOf(current)!} alt="" draggable={false} />}
          </span>
          <div className="look-current-text">
            <p className="look-current-name">
              {current ? current.name : "No look"}
              {current && (
                <span className="look-kanji" lang="ja">
                  {current.kanji}
                </span>
              )}
              {look?.recipe && look.id !== "custom" && <span className="badge">Edited</span>}
            </p>
            <p className="look-current-meaning">{current ? current.meaning : "Original colors"}</p>
          </div>
          {look && (
            <button type="button" className="icon-button" aria-label="Remove the look" title="Remove the look" onClick={() => choose(null)}>
              <X size={15} aria-hidden="true" />
            </button>
          )}
        </div>
        {look ? (
          <Strength look={look} onChange={(strength) => updateSettings({ look: { ...look, strength } }, "Look strength")} />
        ) : (
          <p className="field-hint">Pick a look below, or open Adjust to build your own from the original.</p>
        )}
        {hdr && look && <p className="field-hint status-warn">HDR images keep their colors: looks aren't applied to PQ/HLG yet.</p>}
      </section>

      <div className="look-modes">
        <Segmented
          label="Look panel"
          options={[
            { value: "browse", label: "Looks" },
            { value: "adjust", label: "Adjust" },
          ]}
          value={mode}
          onChange={setMode}
        />
      </div>

      {mode === "browse" ? (
        <Browse look={look} thumbOf={thumbOf} onChoose={choose} onPrefetch={prefetch} />
      ) : recipes ? (
        <Adjust look={look} recipes={recipes} />
      ) : (
        <p className="field-hint look-loading">Loading the controls…</p>
      )}
    </div>
  );
}

function swatchStyle(l: Look) {
  return { background: `linear-gradient(135deg, ${l.swatch[0]}, ${l.swatch[1]} 55%, ${l.swatch[2]})` };
}

function Strength({ look, onChange }: { look: LookSettings; onChange: (v: number) => void }) {
  return (
    <div className="quality-control">
      <div className="setting-row">
        <label className="field-label" htmlFor="look-strength">
          Strength
        </label>
        <span className="numeric-value">{look.strength}%</span>
      </div>
      <input
        id="look-strength"
        className="range-input"
        type="range"
        min="0"
        max="100"
        step="5"
        value={look.strength}
        aria-valuetext={`${look.strength}%`}
        onChange={(e) => onChange(Number(e.target.value))}
        onDoubleClick={() => onChange(100)}
      />
      <div className="range-labels">
        <span>Subtle</span>
        <span>Full</span>
      </div>
    </div>
  );
}

// ---- Browse.

type Filter = SeasonId | "all";

function Browse({
  look,
  thumbOf,
  onChoose,
  onPrefetch,
}: {
  look: LookSettings | null;
  thumbOf: (l: Look | null) => string | null;
  onChoose: (id: LookId | null) => void;
  onPrefetch: (id: LookId) => void;
}) {
  const [filter, setFilter] = useState<Filter>("all");
  const seasons = filter === "all" ? SEASONS : SEASONS.filter((s) => s.id === filter);

  const tile = (l: Look | null, key: string) => {
    const active = (look?.id ?? null) === (l?.id ?? null);
    const url = thumbOf(l);
    return (
      <button
        key={key}
        type="button"
        className={`look-tile${active ? " is-active" : ""}`}
        aria-pressed={active}
        aria-label={l ? `${l.name}, ${l.meaning}` : "No look, original colors"}
        title={l?.description}
        onClick={() => onChoose(l?.id ?? null)}
        onPointerEnter={l ? () => onPrefetch(l.id) : undefined}
        onFocus={l ? () => onPrefetch(l.id) : undefined}
      >
        <span className="look-thumb" style={url ? undefined : swatchStyle(l ?? CUSTOM_LOOK)}>
          {url && <img src={url} alt="" draggable={false} />}
          {!l && (
            <span className="look-thumb-icon">
              <ImageOff size={14} aria-hidden="true" />
            </span>
          )}
          {l?.id === "custom" && (
            <span className="look-thumb-icon">
              <Pencil size={14} aria-hidden="true" />
            </span>
          )}
        </span>
        <span className="look-name">{l ? l.name : "Original"}</span>
        <span className="look-meaning">
          {l && (
            <span className="look-kanji" lang="ja">
              {l.kanji}
            </span>
          )}
          {l ? l.meaning : "No look"}
        </span>
      </button>
    );
  };

  return (
    <section className="setting-section look-browse" aria-label="Looks">
      <ChipGroup
        label="Season"
        options={[{ value: "all" as Filter, label: "All" }, ...SEASONS.map((s) => ({ value: s.id as Filter, label: s.id === "rainy" ? "Rainy" : s.name, hint: `${s.kanji} · ${s.months}` }))]}
        value={filter}
        onChange={setFilter}
      />
      <div className="look-grid">
        {tile(null, "original")}
        {tile(CUSTOM_LOOK, "custom")}
      </div>
      {seasons.map((season) => (
        <div key={season.id} className="look-group" role="group" aria-label={season.name}>
          <p className="look-season">
            {season.name}{" "}
            <span className="look-kanji" lang="ja">
              {season.kanji}
            </span>{" "}
            <span className="muted">· {season.months}</span>
          </p>
          <div className="look-grid">{LOOKS.filter((l) => l.season === season.id).map((l) => tile(l, l.id))}</div>
        </div>
      ))}
      {look && look.id !== "custom" && (
        <p className="field-hint">
          <strong>{lookById(look.id).name}</strong> ({lookById(look.id).meaning}). {lookById(look.id).description}
        </p>
      )}
    </section>
  );
}

/** Wrapping radio chips. Arrow keys move the choice. */
export function ChipGroup<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: { value: T; label: string; hint?: string }[];
  value: T;
  onChange: (v: T) => void;
}) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const current = options.findIndex((o) => o.value === value);
  const onKeyDown = (event: React.KeyboardEvent) => {
    const delta = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!delta) return;
    event.preventDefault();
    const next = (Math.max(current, 0) + delta + options.length) % options.length;
    onChange(options[next].value);
    refs.current[next]?.focus();
  };
  return (
    <div className="chip-group" role="radiogroup" aria-label={label} onKeyDown={onKeyDown}>
      {options.map((o, i) => (
        <button
          key={o.value}
          ref={(el) => {
            refs.current[i] = el;
          }}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          title={o.hint}
          tabIndex={i === Math.max(current, 0) ? 0 : -1}
          className={`chip${o.value === value ? " is-active" : ""}`}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

// ---- Adjust.

const signed = (v: number) => (v > 0 ? `+${v}` : v < 0 ? `−${-v}` : "0");
const ev = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${(Math.abs(v) / 100).toFixed(2)} EV`;
const degrees = (v: number) => `${v}°`;
const plain = (v: number) => String(v);

const TRACKS = {
  exposure: "linear-gradient(to right, #1f1f1f, #f2f2f2)",
  temperature: "linear-gradient(to right, #4f86d8, #cfcfcf, #e3a144)",
  tint: "linear-gradient(to right, #4da35a, #cfcfcf, #c25bb5)",
  saturation: "linear-gradient(to right, #8c8c8c, #d84c6f)",
};

function Adjust({ look, recipes }: { look: LookSettings | null; recipes: Recipe[] }) {
  const updateSettings = useWorkspaceStore((s) => s.setEdit);
  const id = look?.id ?? "custom";
  const base = baseRecipe(recipes, id);
  const recipe = look?.recipe ?? base;
  const edited = !sameRecipe(recipe, base);
  const name = lookById(id).name;

  const edit = (change: (r: Recipe) => void) => {
    const next: Recipe = structuredClone(recipe);
    change(next);
    const strength = look?.strength || 100;
    updateSettings({ look: { id, strength, recipe: sameRecipe(next, base) ? null : next } }, "Adjust look");
  };
  const set = <K extends keyof Recipe>(key: K) => (v: Recipe[K]) => edit((r) => void (r[key] = v));

  const used = recipe.bands.map((b, i) => ({ b, i })).filter(({ b }) => b.width > 0);
  const free = recipe.bands.findIndex((b) => b.width <= 0);

  return (
    <section className="look-adjust" aria-label={`Adjust ${name}`}>
      <div className="adjust-head">
        <p className="field-hint">
          {look ? (
            <>
              The controls that make up <strong>{name}</strong>. Changes show at once; Space compares with the original.
            </>
          ) : (
            <>Build your own look from the original. Changes show at once; Space compares with the original.</>
          )}
        </p>
        {edited && (
          <button type="button" className="text-button" onClick={() => updateSettings({ look: look ? { ...look, recipe: null } : null }, "Reset adjustments")}>
            <RotateCcw size={13} aria-hidden="true" />
            {look && look.id !== "custom" ? `Reset to ${name}` : "Reset all"}
          </button>
        )}
      </div>

      <Group title="Light" open changed={["exposure", "contrast", "fade", "soften"].some((k) => recipe[k as keyof Recipe] !== base[k as keyof Recipe])}>
        <Control label="Exposure" value={recipe.exposure} base={base.exposure} min={-100} max={100} step={5} format={ev} track={TRACKS.exposure} onChange={set("exposure")} />
        <Control label="Contrast" value={recipe.contrast} base={base.contrast} min={-50} max={60} format={signed} onChange={set("contrast")} />
        <Control label="Fade blacks" value={recipe.fade} base={base.fade} min={0} max={120} format={plain} onChange={set("fade")} hint="Lifts the darkest tones for a soft, filmic look." />
        <Control label="Soften whites" value={recipe.soften} base={base.soften} min={0} max={120} format={plain} onChange={set("soften")} hint="Lowers the brightest tones with a gentle roll-off." />
      </Group>

      <Group title="Color" open changed={["temperature", "tint", "saturation", "vibrance", "cleanHighlights"].some((k) => recipe[k as keyof Recipe] !== base[k as keyof Recipe])}>
        <Control label="Temperature" value={recipe.temperature} base={base.temperature} min={-100} max={100} format={signed} track={TRACKS.temperature} onChange={set("temperature")} />
        <Control label="Tint" value={recipe.tint} base={base.tint} min={-100} max={100} format={signed} track={TRACKS.tint} onChange={set("tint")} />
        <Control label="Saturation" value={recipe.saturation} base={base.saturation} min={-100} max={100} format={signed} track={TRACKS.saturation} onChange={set("saturation")} />
        <Control label="Vibrance" value={recipe.vibrance} base={base.vibrance} min={-100} max={100} format={signed} onChange={set("vibrance")} hint="Adds color to muted colors and spares skin tones." />
        <Control label="Clean highlights" value={recipe.cleanHighlights} base={base.cleanHighlights} min={0} max={100} format={plain} onChange={set("cleanHighlights")} hint="Removes color cast from near-white areas." />
      </Group>

      <Group title="Toning" changed={!sameTone(recipe.shadows, base.shadows) || !sameTone(recipe.highlights, base.highlights)}>
        <ToneControls label="Shadows" tone={recipe.shadows} base={base.shadows} onChange={set("shadows")} />
        <ToneControls label="Highlights" tone={recipe.highlights} base={base.highlights} onChange={set("highlights")} />
      </Group>

      <Group title="Selective color" changed={JSON.stringify(recipe.bands) !== JSON.stringify(base.bands)} count={used.length}>
        {used.length === 0 && <p className="field-hint">This look doesn't change individual colors. Add one below.</p>}
        {used.map(({ b, i }) => (
          <BandControls
            key={i}
            band={b}
            base={base.bands[i].width > 0 ? base.bands[i] : { ...EMPTY_BAND, hue: b.hue, width: 30 }}
            onChange={(next) => edit((r) => void (r.bands[i] = next))}
            onRemove={() => edit((r) => void (r.bands[i] = { ...EMPTY_BAND }))}
          />
        ))}
        {free >= 0 && (
          <div className="band-add">
            <span className="field-hint">
              <Plus size={12} aria-hidden="true" /> Add a color
            </span>
            <div className="band-add-swatches">
              {[25, 55, 100, 140, 195, 255, 300, 340].map((hue) => (
                <button
                  key={hue}
                  type="button"
                  className="band-swatch"
                  style={{ background: hueColor(hue) }}
                  aria-label={`Add ${hueName(hue).toLowerCase()}`}
                  title={hueName(hue)}
                  onClick={() => edit((r) => void (r.bands[free] = { hue, width: 30, shift: 0, saturation: 0, lightness: 0 }))}
                />
              ))}
            </div>
          </div>
        )}
      </Group>
    </section>
  );
}

const sameTone = (a: { hue: number; amount: number }, b: { hue: number; amount: number }) => a.hue === b.hue && a.amount === b.amount;

/** A collapsible group of controls. */
function Group({ title, open, changed, count, children }: { title: string; open?: boolean; changed?: boolean; count?: number; children: React.ReactNode }) {
  return (
    <details className="adjust-group" open={open}>
      <summary>
        <ChevronRight size={14} className="adjust-chevron" aria-hidden="true" />
        <span>{title}</span>
        {count !== undefined && count > 0 && <span className="muted">{count}</span>}
        {changed && <span className="changed-dot" title="Changed from the look" aria-label="changed" />}
      </summary>
      <div className="adjust-body">{children}</div>
    </details>
  );
}

/** One slider: label, value, a mark at the look's own value, and reset (button or double-click). */
export function Control({
  label,
  value,
  base,
  min,
  max,
  step = 1,
  format,
  track,
  hint,
  onChange,
}: {
  label: string;
  value: number;
  base: number;
  min: number;
  max: number;
  step?: number;
  format: (v: number) => string;
  track?: string;
  hint?: string;
  onChange: (v: number) => void;
}) {
  const id = useId();
  const changed = value !== base;
  // The look's own value can sit outside the slider's usual range.
  const lo = Math.min(min, base, value);
  const hi = Math.max(max, base, value);
  const mark = ((base - lo) / (hi - lo)) * 100;
  return (
    <div className={`control${changed ? " is-changed" : ""}`}>
      <div className="control-head">
        <label htmlFor={id} title={hint}>
          {label}
        </label>
        <span className="control-value">{format(value)}</span>
        <button
          type="button"
          className="control-reset"
          aria-label={`Reset ${label} to ${format(base)}`}
          title={`Reset to ${format(base)}`}
          disabled={!changed}
          onClick={() => onChange(base)}
        >
          <RotateCcw size={11} aria-hidden="true" />
        </button>
      </div>
      <div className="control-track">
        {track && <span className="control-gradient" style={{ background: track }} aria-hidden="true" />}
        <span className="control-mark" style={{ left: `calc(${mark}% + ${(0.5 - mark / 100) * 14}px)` }} aria-hidden="true" />
        <input
          id={id}
          type="range"
          className="control-range"
          min={lo}
          max={hi}
          step={step}
          value={value}
          aria-valuetext={format(value)}
          aria-description={hint}
          onChange={(e) => onChange(Number(e.target.value))}
          onDoubleClick={() => onChange(base)}
        />
      </div>
    </div>
  );
}

function ToneControls({
  label,
  tone,
  base,
  onChange,
}: {
  label: string;
  tone: { hue: number; amount: number };
  base: { hue: number; amount: number };
  onChange: (t: { hue: number; amount: number }) => void;
}) {
  return (
    <div className="tone-controls">
      <p className="adjust-sub">
        <span className="band-dot" style={{ background: tone.amount > 0 ? hueColor(tone.hue) : "var(--surface-muted)" }} aria-hidden="true" />
        {label}
      </p>
      <Control label="Hue" value={tone.hue} base={base.hue} min={0} max={359} format={degrees} track={HUE_TRACK} onChange={(hue) => onChange({ ...tone, hue })} />
      <Control
        label="Amount"
        value={tone.amount}
        base={base.amount}
        min={0}
        max={80}
        format={plain}
        track={`linear-gradient(to right, #8c8c8c, ${hueColor(tone.hue)})`}
        onChange={(amount) => onChange({ ...tone, amount })}
      />
    </div>
  );
}

function BandControls({ band, base, onChange, onRemove }: { band: BandRecipe; base: BandRecipe; onChange: (b: BandRecipe) => void; onRemove: () => void }) {
  const [open, setOpen] = useState(false);
  const field = <K extends keyof BandRecipe>(key: K) => (v: number) => onChange({ ...band, [key]: v });
  const changed = JSON.stringify(band) !== JSON.stringify(base);
  const summary = useMemo(
    () =>
      [band.shift && `hue ${signed(band.shift)}`, band.saturation && `sat ${signed(band.saturation)}`, band.lightness && `light ${signed(band.lightness)}`]
        .filter(Boolean)
        .join(" · ") || "no change",
    [band],
  );
  const name = hueName(band.hue);
  return (
    <div className={`band${open ? " is-open" : ""}`}>
      <div className="band-head">
        <button type="button" className="band-toggle" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <ChevronRight size={14} className="adjust-chevron" aria-hidden="true" />
          <span className="band-dot" style={{ background: hueColor(band.hue) }} aria-hidden="true" />
          <span className="band-name">{name}</span>
          <span className="band-summary">{summary}</span>
          {changed && <span className="changed-dot" aria-label="changed" />}
        </button>
        <button type="button" className="icon-button icon-button-sm" aria-label={`Remove ${name.toLowerCase()}`} title="Remove" onClick={onRemove}>
          <X size={13} aria-hidden="true" />
        </button>
      </div>
      {open && (
        <div className="band-body">
          <Control
            label="Hue shift"
            value={band.shift}
            base={base.shift}
            min={-45}
            max={45}
            format={signed}
            track={`linear-gradient(to right, ${hueColor(band.hue - 45)}, ${hueColor(band.hue)}, ${hueColor(band.hue + 45)})`}
            onChange={field("shift")}
          />
          <Control
            label="Saturation"
            value={band.saturation}
            base={base.saturation}
            min={-100}
            max={100}
            format={signed}
            track={`linear-gradient(to right, #8c8c8c, ${hueColor(band.hue, 0.2)})`}
            onChange={field("saturation")}
          />
          <Control
            label="Lightness"
            value={band.lightness}
            base={base.lightness}
            min={-80}
            max={80}
            format={signed}
            track={`linear-gradient(to right, ${hueColor(band.hue, 0.1, 0.35)}, ${hueColor(band.hue, 0.1, 0.92)})`}
            onChange={field("lightness")}
          />
          <Control label="Target" value={band.hue} base={base.hue} min={0} max={359} format={degrees} track={HUE_TRACK} onChange={field("hue")} hint="Which colors this row changes." />
          <Control label="Range" value={band.width} base={base.width} min={10} max={90} format={degrees} onChange={field("width")} hint="How wide a range of hues around the target is affected." />
        </div>
      )}
    </div>
  );
}
