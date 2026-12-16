// Typed wrappers for the Rust commands. The types mirror src-tauri/src (serde camelCase).
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type FormatId = "jpeg" | "png" | "webp" | "tiff" | "avif" | "heic";

export type FormatEntry = {
  id: FormatId;
  name: string;
  extensions: string[];
  mime: string;
  alpha: boolean;
  bitDepths: number[];
  float: boolean;
  animation: boolean;
  lossless: boolean;
  lossy: boolean;
  defaultLossless: boolean;
  defaultQuality: number;
  metadata: { exif: boolean; xmp: boolean; icc: boolean };
  read: boolean;
  write: boolean;
  note: string | null;
};

export type Cicp = { primaries: number; transfer: number; matrix: number; fullRange: boolean };

export type SourceInfo = {
  format: FormatId;
  width: number;
  height: number;
  bitDepth: number;
  float: boolean;
  channels: number;
  alpha: boolean;
  grayscale: boolean;
  cicp: Cicp | null;
  gainMap: boolean;
  animated: boolean;
  cmyk: boolean;
  decoder: string;
  orientation: number;
};

export type MetadataSummary = {
  exif: boolean;
  xmp: boolean;
  icc: boolean;
  gps: boolean;
  iccDescription: string | null;
};

export type Inspection = {
  info: SourceInfo;
  metadata: MetadataSummary;
  fileSize: number;
  exifUnreadable: boolean;
};

export type Severity = "info" | "warn" | "block";

export type Warning = {
  kind: string;
  severity: Severity;
  message: string;
  suggestion: FormatId | null;
};

export type ConvertSettings = {
  format: FormatId;
  lossless: boolean;
  quality: number;
  keepMetadata: boolean;
  stripGps: boolean;
  background: [number, number, number];
  verify: boolean;
};

export type Conflict = "rename" | "overwrite" | "skip";

export type OutputSettings = {
  dir: string | null;
  template: string;
  conflict: Conflict;
};

export type Kept = { source: boolean; output: boolean };

export type VerifyReport = {
  width: number;
  height: number;
  bitDepth: number;
  channels: number;
  alpha: boolean;
  icc: Kept;
  iccIdentical: boolean;
  iccDescription: string | null;
  exif: Kept;
  xmp: Kept;
  gps: Kept;
  pixelsIdentical: boolean;
  psnr: number | null;
  decoder: string;
};

export type ConvertReport = {
  source: string;
  output: string | null;
  bytesIn: number;
  bytesOut: number;
  warnings: Warning[];
  verify: VerifyReport | null;
  elapsedMs: number;
};

export type UiError = { code: string; message: string; detail: string };

export type ItemResult =
  | { status: "done"; report: ConvertReport }
  | { status: "failed"; path: string; error: UiError };

export type ItemEvent = { index: number; total: number; result: ItemResult };

/** Rust errors arrive as UiError; anything else (IPC failure) is wrapped to the same shape. */
export function toUiError(error: unknown): UiError {
  if (error && typeof error === "object" && "message" in error && "code" in error) return error as UiError;
  return { code: "internal", message: "Something went wrong inside Pictotoy.", detail: String(error) };
}

export const inDesktopApp = isTauri();

export const ipc = {
  listFormats: () => invoke<FormatEntry[]>("list_formats"),
  expandPaths: (paths: string[]) => invoke<string[]>("expand_paths", { paths }),
  inspect: (path: string) => invoke<Inspection>("inspect", { path }),
  plan: (paths: string[], settings: ConvertSettings) =>
    invoke<Record<string, Warning[]>>("plan", { paths, settings }),
  /** Preview bytes (JPEG or PNG with the source ICC profile embedded) as an object URL. */
  preview: async (path: string, maxEdge: number) => {
    const bytes = await invoke<ArrayBuffer>("preview", { path, maxEdge });
    const view = new Uint8Array(bytes);
    const type = view[0] === 0x89 ? "image/png" : "image/jpeg";
    return URL.createObjectURL(new Blob([view], { type }));
  },
  convert: (paths: string[], settings: ConvertSettings, output: OutputSettings) =>
    invoke<ItemResult[]>("convert", { paths, settings, output }),
  onConvertItem: (handler: (event: ItemEvent) => void): Promise<UnlistenFn> =>
    listen<ItemEvent>("convert://item", (event) => handler(event.payload)),
};
