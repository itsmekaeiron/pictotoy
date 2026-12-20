// The Convert tab's "More versions": extra files saved from each photo with the same edits.
import { ChevronDown, Plus, X } from "lucide-react";
import type { Fill } from "./frame";
import type { FormatId, Variant } from "./ipc";
import { useWorkspaceStore } from "./store";
import { SHAPES, VERSION_SIZES, VERSION_TEMPLATES, addVersion, cleanSuffix, describeVersion, makeVersion, uniqueSuffix } from "./versions";

const NO_VERSIONS: Variant[] = [];

const FILLS: { value: string; label: string; fill: Fill | null }[] = [
  { value: "crop", label: "Crop to fit", fill: null },
  { value: "blur", label: "Blur around", fill: { mode: "blur" } },
  { value: "mirror", label: "Mirror around", fill: { mode: "mirror" } },
];

function Select({ id, label, value, onChange, children }: { id: string; label: string; value: string; onChange: (v: string) => void; children: React.ReactNode }) {
  return (
    <div className="version-field">
      <label className="version-field-label" htmlFor={id}>
        {label}
      </label>
      <div className="select-wrap">
        <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
          {children}
        </select>
        <ChevronDown size={15} aria-hidden="true" />
      </div>
    </div>
  );
}

export function VersionsSection() {
  const variants = useWorkspaceStore((s) => s.settings.variants) ?? NO_VERSIONS;
  const formats = useWorkspaceStore((s) => s.formats);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  const writable = formats.filter((f) => f.write);
  const set = (next: Variant[]) => updateSettings({ variants: next });
  const change = (i: number, patch: Partial<Variant>) => set(variants.map((v, n) => (n === i ? { ...v, ...patch } : v)));

  return (
    <section className="setting-section" aria-labelledby="versions-label">
      <p className="field-label" id="versions-label">
        More versions
      </p>
      <p className="field-hint versions-hint">Save extra files from each photo, with the same edits: another format, size or shape.</p>
      {variants.map((v, i) => {
        const id = `version-${i}`;
        const others = variants.filter((_, n) => n !== i).map((o) => o.suffix);
        return (
          <div key={i} className="version-card" role="group" aria-label={`Version ${i + 1}: ${describeVersion(v, formats)}`}>
            <div className="version-head">
              <label className="version-name" htmlFor={`${id}-suffix`}>
                <span className="muted">name-</span>
                <input
                  id={`${id}-suffix`}
                  className="text-input version-suffix"
                  value={v.suffix}
                  aria-label="File name ending"
                  onChange={(e) => change(i, { suffix: cleanSuffix(e.target.value) })}
                  onBlur={() => change(i, { suffix: uniqueSuffix(v.suffix, others) })}
                />
              </label>
              <button type="button" className="icon-button" aria-label={`Remove the ${v.suffix} version`} title="Remove" onClick={() => set(variants.filter((_, n) => n !== i))}>
                <X size={14} aria-hidden="true" />
              </button>
            </div>
            <div className="version-fields">
              <Select
                id={`${id}-format`}
                label="Format"
                value={v.format}
                onChange={(f) => {
                  const next = makeVersion(formats, f as FormatId, { suffix: v.suffix, maxEdge: v.maxEdge, aspect: v.aspect, fill: v.fill });
                  if (next) change(i, next);
                }}
              >
                {writable.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </Select>
              <Select id={`${id}-size`} label="Long edge" value={String(v.maxEdge ?? "full")} onChange={(s) => change(i, { maxEdge: s === "full" ? null : Number(s) })}>
                {VERSION_SIZES.map((s) => (
                  <option key={String(s)} value={String(s ?? "full")}>
                    {s === null ? "Full size" : `${s} px`}
                  </option>
                ))}
                {v.maxEdge !== null && !VERSION_SIZES.includes(v.maxEdge as (typeof VERSION_SIZES)[number]) && <option value={String(v.maxEdge)}>{v.maxEdge} px</option>}
              </Select>
              <Select
                id={`${id}-shape`}
                label="Shape"
                value={v.aspect ? v.aspect.join(":") : "same"}
                onChange={(s) => {
                  const shape = SHAPES.find((o) => (o.aspect ? o.aspect.join(":") : "same") === s);
                  change(i, { aspect: shape?.aspect ?? null, fill: shape?.aspect ? v.fill : null });
                }}
              >
                {SHAPES.map((o) => (
                  <option key={o.label} value={o.aspect ? o.aspect.join(":") : "same"}>
                    {o.aspect ? o.label : "Same as the photo"}
                  </option>
                ))}
              </Select>
              {v.aspect && (
                <Select
                  id={`${id}-fill`}
                  label="Fit"
                  value={v.fill?.mode ?? "crop"}
                  onChange={(m) => change(i, { fill: FILLS.find((o) => o.value === m)?.fill ?? null })}
                >
                  {FILLS.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </Select>
              )}
            </div>
          </div>
        );
      })}
      <div className="chip-group versions-add" role="group" aria-label="Add a version">
        {VERSION_TEMPLATES.map((t) => {
          const v = t.make(formats);
          return (
            <button key={t.id} type="button" className="chip" disabled={!v} title={v ? describeVersion(v, formats) : undefined} onClick={() => v && set(addVersion(variants, v))}>
              <Plus size={12} aria-hidden="true" /> {t.label}
            </button>
          );
        })}
      </div>
    </section>
  );
}
