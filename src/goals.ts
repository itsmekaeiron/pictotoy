// Goal cards: "What are you making?" A friendlier face on the built-in presets. A goal sets only
// the output (format, compression, metadata, size, AI upscale); the photo's look, retouch and
// framing stay as they are.
import type { ConvertSettings, FormatEntry, FormatId, UpscaleSettings } from "./ipc";

export type GoalId = "windows" | "share" | "smaller" | "perfect" | "print" | "bigger";

export type Goal = {
  id: GoalId;
  title: string;
  /** What it does, in a few words. */
  line: string;
  /** The longer summary shown once picked; `{size}` is filled in when known. */
  summary: string;
  /** The Convert button: "Convert 12 photos for sharing". */
  action: (what: string) => string;
  formats: FormatId[];
  patch: Partial<ConvertSettings> & { lossless: boolean; quality: number; keepMetadata: boolean; stripGps: boolean; maxEdge: number | null };
  upscale?: UpscaleSettings;
};

export const GOALS: Goal[] = [
  {
    id: "windows",
    title: "Open on Windows",
    line: "JPEG · keeps date and place",
    summary: "JPEG, quality 95, opens anywhere. Date, camera and place are kept.",
    action: (what) => `Convert ${what} to open anywhere`,
    formats: ["jpeg"],
    patch: { lossless: false, quality: 95, keepMetadata: true, stripGps: false, maxEdge: null },
  },
  {
    id: "share",
    title: "Share online",
    line: "JPEG · 2048 px · info removed",
    summary: "JPEG, quality 90 · long edge up to 2048 px · location and camera info removed.",
    action: (what) => `Convert ${what} for sharing`,
    formats: ["jpeg"],
    patch: { lossless: false, quality: 90, keepMetadata: false, stripGps: true, maxEdge: 2048 },
  },
  {
    id: "smaller",
    title: "Make smaller",
    line: "WebP · up to 2560 px",
    summary: "WebP, quality 82 · long edge up to 2560 px · info removed. Small files that load fast.",
    action: (what) => `Make ${what} smaller`,
    formats: ["webp"],
    patch: { lossless: false, quality: 82, keepMetadata: false, stripGps: true, maxEdge: 2560 },
  },
  {
    id: "perfect",
    title: "Keep a perfect copy",
    line: "Lossless · everything kept",
    summary: "Lossless JPEG XL (PNG where unavailable): every pixel, bit depth and tag kept, location too.",
    action: (what) => `Make perfect copies of ${what}`,
    formats: ["jxl", "png"],
    patch: { lossless: true, quality: 100, keepMetadata: true, stripGps: false, maxEdge: null },
  },
  {
    id: "print",
    title: "Print",
    line: "TIFF · full quality",
    summary: "Lossless TIFF that keeps 16-bit depth and the color profile. Location removed.",
    action: (what) => `Convert ${what} for print`,
    formats: ["tiff"],
    patch: { lossless: true, quality: 100, keepMetadata: true, stripGps: true, maxEdge: null },
  },
  {
    id: "bigger",
    title: "Bigger & sharper",
    line: "AI 2× · PNG",
    summary: "Twice the size with the AI upscaler, saved as lossless PNG. Location removed.",
    action: (what) => `Make ${what} bigger and sharper`,
    formats: ["png"],
    patch: { lossless: true, quality: 100, keepMetadata: true, stripGps: true, maxEdge: null },
    upscale: { factor: 2, model: "photo", denoise: 100 },
  },
];

/** The format a goal writes in this build: its first writable choice. */
export function goalFormat(goal: Goal, formats: FormatEntry[]): FormatId | null {
  return goal.formats.find((id) => formats.some((f) => f.id === id && f.write)) ?? null;
}

/** The settings after picking `goal`: its output, the edits untouched. Null if this build can't write it. */
export function applyGoal(goal: Goal, settings: ConvertSettings, formats: FormatEntry[]): ConvertSettings | null {
  const format = goalFormat(goal, formats);
  if (!format) return null;
  return { ...settings, ...goal.patch, format, upscale: goal.upscale ?? null };
}

/** The goal the settings match exactly (output only), or null for settings of the user's own. */
export function matchGoal(settings: ConvertSettings, formats: FormatEntry[]): Goal | null {
  return (
    GOALS.find((goal) => {
      const want = applyGoal(goal, settings, formats);
      if (!want) return false;
      const up = (u: UpscaleSettings | null) => (u ? `${u.factor}|${u.model}|${u.denoise}` : null);
      return (
        want.format === settings.format &&
        want.lossless === settings.lossless &&
        (want.lossless || want.quality === settings.quality) &&
        want.keepMetadata === settings.keepMetadata &&
        (!want.keepMetadata || want.stripGps === settings.stripGps) &&
        want.maxEdge === settings.maxEdge &&
        up(want.upscale) === up(settings.upscale)
      );
    }) ?? null
  );
}

/** The output settings in a few words, for settings that aren't one of the goals. */
export function describeOutput(s: ConvertSettings, formatName: string): string {
  const parts = [
    s.lossless ? `${formatName}, lossless` : `${formatName}, quality ${s.quality}`,
    s.upscale ? `${s.upscale.factor}× larger${s.upscale.model === "lanczos" ? "" : " with AI"}` : null,
    s.maxEdge ? `long edge up to ${s.maxEdge} px` : null,
    !s.keepMetadata ? "camera info and location removed" : s.stripGps ? "camera info kept, location removed" : "camera info and location kept",
  ];
  return parts.filter(Boolean).join(" · ");
}

/** Why a goal can't be picked here, or null. */
export function goalUnavailable(goal: Goal, formats: FormatEntry[], upscaler: { available: boolean; reason?: string | null } | null): string | null {
  if (formats.length > 0 && !goalFormat(goal, formats)) return "This build can't write that format.";
  if (goal.upscale && upscaler && !upscaler.available) return upscaler.reason ?? "The AI upscaler can't run on this computer.";
  return null;
}
