// Conversion presets: a few built in, plus the user's own, kept in this computer's local storage.
import type { ConvertSettings, FormatEntry, FormatId } from "./ipc";

export type Preset = {
  id: string;
  name: string;
  description: string;
  custom: boolean;
  /** The settings to apply, given what this build can write. */
  settings: (formats: FormatEntry[]) => ConvertSettings;
};

const BASE: ConvertSettings = {
  format: "png",
  lossless: true,
  quality: 100,
  keepMetadata: true,
  stripGps: true,
  background: [255, 255, 255],
  verify: true,
  retouch: null,
  look: null,
  upscale: null,
  maxEdge: null,
  frame: null,
  variants: [],
};

/** The first of `ids` this build can write (the last is the fallback). */
function firstWritable(formats: FormatEntry[], ids: FormatId[]): FormatEntry | undefined {
  return ids.map((id) => formats.find((f) => f.id === id)).find((f) => f?.write) ?? formats.find((f) => f.id === ids[ids.length - 1]);
}

function builtIn(
  id: string,
  name: string,
  description: string,
  candidates: FormatId[],
  patch: Partial<ConvertSettings> & { lossless: boolean },
): Preset {
  return {
    id,
    name,
    description,
    custom: false,
    settings: (formats) => {
      const format = firstWritable(formats, candidates)?.id ?? candidates[candidates.length - 1];
      return { ...BASE, ...patch, format };
    },
  };
}

export const BUILT_IN_PRESETS: Preset[] = [
  builtIn(
    "default",
    "Default",
    "Lossless PNG: pixels, bit depth and metadata kept, location removed.",
    ["png"],
    { lossless: true, quality: 100 },
  ),
  builtIn(
    "web",
    "Web",
    "WebP at quality 82, long edge up to 2560 px, metadata removed. Small files that load fast.",
    ["webp"],
    { lossless: false, quality: 82, maxEdge: 2560, keepMetadata: false },
  ),
  builtIn(
    "archive",
    "Archive · Lossless",
    "Lossless JPEG XL (PNG where unavailable): every pixel, bit depth, HDR value and tag kept.",
    ["jxl", "png"],
    { lossless: true, quality: 100, keepMetadata: true, stripGps: false },
  ),
  builtIn(
    "social",
    "Social",
    "JPEG at quality 90, long edge up to 2048 px, metadata and location removed.",
    ["jpeg"],
    { lossless: false, quality: 90, maxEdge: 2048, keepMetadata: false },
  ),
  builtIn(
    "ios-windows",
    "iPhone → Windows",
    "HEIC and ProRAW to JPEG at quality 95 that opens anywhere. Date, camera and location kept.",
    ["jpeg"],
    { lossless: false, quality: 95, keepMetadata: true, stripGps: false },
  ),
  builtIn(
    "print",
    "Print",
    "Lossless TIFF that keeps 16-bit depth and the color profile. Location removed.",
    ["tiff"],
    { lossless: true, quality: 100, keepMetadata: true, stripGps: true },
  ),
];

const STORAGE_KEY = "pictotoy.presets.v1";

type StoredPreset = { id: string; name: string; settings: ConvertSettings };

function readStored(): StoredPreset[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? "[]");
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (p): p is StoredPreset => typeof p?.id === "string" && typeof p?.name === "string" && typeof p?.settings?.format === "string",
    );
  } catch {
    return [];
  }
}

function toPreset(p: StoredPreset): Preset {
  // Settings saved by an older version get today's defaults for anything they lack.
  const settings = { ...BASE, ...p.settings };
  return { id: p.id, name: p.name, description: "Your preset.", custom: true, settings: () => settings };
}

export function loadCustomPresets(): Preset[] {
  return readStored().map(toPreset);
}

/** Save `settings` under `name` (replacing a preset of the same name). Returns the new list. */
export function saveCustomPreset(name: string, settings: ConvertSettings): { presets: Preset[]; id: string } {
  const stored = readStored();
  const existing = stored.find((p) => p.name.toLowerCase() === name.toLowerCase());
  const id = existing?.id ?? `custom-${crypto.randomUUID()}`;
  const next = [...stored.filter((p) => p.id !== id), { id, name, settings }].sort((a, b) => a.name.localeCompare(b.name));
  localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  return { presets: next.map(toPreset), id };
}

export function deleteCustomPreset(id: string): Preset[] {
  const next = readStored().filter((p) => p.id !== id);
  localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  return next.map(toPreset);
}

/** A stable key for comparing settings, whatever order their fields were written in. */
export function settingsKey(s: ConvertSettings) {
  const upscale = s.upscale ? [s.upscale.factor, s.upscale.model, s.upscale.denoise] : null;
  return JSON.stringify([
    s.format,
    s.lossless,
    s.lossless ? null : s.quality,
    s.keepMetadata,
    s.keepMetadata ? s.stripGps : null,
    s.background,
    s.verify,
    s.retouch ? [s.retouch.smooth, s.retouch.texture, s.retouch.even, s.retouch.brighten, s.retouch.glow, s.retouch.warmth] : null,
    s.look ? [s.look.id, s.look.strength, s.look.recipe ?? null] : null,
    upscale,
    s.maxEdge,
  ]);
}

/** The preset the current settings match, if any (the user's own first). */
export function matchPreset(presets: Preset[], formats: FormatEntry[], settings: ConvertSettings) {
  const key = settingsKey(settings);
  return presets.find((p) => settingsKey(p.settings(formats)) === key) ?? null;
}
