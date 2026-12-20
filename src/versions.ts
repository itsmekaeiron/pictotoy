// More versions of each photo ("variants"): extra files saved with the same edits, in another
// format, size or shape. Pure helpers shared by the Convert tab and its tests.
import type { Fill } from "./frame";
import type { FormatEntry, FormatId, Variant } from "./ipc";

export type VersionTemplate = { id: string; label: string; make: (formats: FormatEntry[]) => Variant | null };

/** A version in \`format\` with that format's usual compression. Null if this build can't write it. */
export function makeVersion(formats: FormatEntry[], format: FormatId, patch: Partial<Variant> = {}): Variant | null {
  const entry = formats.find((f) => f.id === format && f.write);
  if (!entry) return null;
  return { suffix: format, format, lossless: entry.defaultLossless, quality: null, maxEdge: null, aspect: null, fill: null, ...patch };
}

/** The first of \`ids\` this build writes. */
const firstWritable = (formats: FormatEntry[], ids: FormatId[]) => ids.find((id) => formats.some((f) => f.id === id && f.write));

const BLUR: Fill = { mode: "blur" };

/** Ready-made versions people often want. */
export const VERSION_TEMPLATES: VersionTemplate[] = [
  {
    id: "web",
    label: "Web",
    make: (formats) => {
      const f = firstWritable(formats, ["webp", "jpeg"]);
      return f ? makeVersion(formats, f, { suffix: "web", maxEdge: 2048 }) : null;
    },
  },
  {
    id: "square",
    label: "Square",
    make: (formats) => makeVersion(formats, "jpeg", { suffix: "square", maxEdge: 1080, aspect: [1, 1] }),
  },
  {
    id: "story",
    label: "Story 9:16",
    make: (formats) => makeVersion(formats, "jpeg", { suffix: "story", maxEdge: 1920, aspect: [9, 16], fill: BLUR }),
  },
  {
    id: "thumb",
    label: "Thumbnail",
    make: (formats) => {
      const f = firstWritable(formats, ["webp", "jpeg"]);
      return f ? makeVersion(formats, f, { suffix: "thumb", maxEdge: 512 }) : null;
    },
  },
];

/** A file-name ending (letters, digits, - and _) not used by \`others\`: "web", "web-2", … */
export function uniqueSuffix(wanted: string, others: string[]): string {
  const base = cleanSuffix(wanted) || "copy";
  const taken = new Set(others.map((s) => s.toLowerCase()));
  if (!taken.has(base.toLowerCase())) return base;
  for (let n = 2; ; n++) if (!taken.has(`${base}-${n}`.toLowerCase())) return `${base}-${n}`;
}

/** What a typed ending may hold: no spaces, dots or path characters. */
export const cleanSuffix = (s: string) =>
  s
    .trim()
    .replace(/\s+/g, "-")
    .replace(/[^\p{L}\p{N}_-]/gu, "")
    .slice(0, 32);

/** \`list\` with \`v\` added under an ending of its own. */
export function addVersion(list: Variant[], v: Variant): Variant[] {
  return [...list, { ...v, suffix: uniqueSuffix(v.suffix, list.map((o) => o.suffix)) }];
}

export const SHAPES: { label: string; aspect: [number, number] | null }[] = [
  { label: "Same", aspect: null },
  { label: "1:1", aspect: [1, 1] },
  { label: "4:5", aspect: [4, 5] },
  { label: "9:16", aspect: [9, 16] },
  { label: "3:2", aspect: [3, 2] },
  { label: "16:9", aspect: [16, 9] },
];

export const VERSION_SIZES = [null, 3840, 2048, 1080, 512] as const;

/** Plain words: "WebP · 2048 px · 9:16, blurred around". */
export function describeVersion(v: Variant, formats: FormatEntry[]): string {
  const name = formats.find((f) => f.id === v.format)?.name ?? v.format.toUpperCase();
  const parts = [name, v.maxEdge ? `${v.maxEdge} px` : "full size"];
  if (v.aspect) {
    const how = v.fill ? { blur: "blurred around", mirror: "mirrored around", color: "filled around" }[v.fill.mode] : "cropped";
    parts.push(`${v.aspect[0]}:${v.aspect[1]}, ${how}`);
  }
  return parts.join(" · ");
}

/** The file a version of \`stem\` is saved as, e.g. "lake-web.webp". */
export function versionFileName(stem: string, v: Variant, formats: FormatEntry[]): string {
  const ext = formats.find((f) => f.id === v.format)?.extensions[0] ?? v.format;
  return `${stem}-${cleanSuffix(v.suffix) || ext}.${ext}`;
}
