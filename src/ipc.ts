// Typed wrappers for the Rust commands. The types mirror src-tauri/src (serde camelCase).
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Fill, FrameSettings } from "./frame";

export type { FrameSettings };

export type FormatId =
  | "jpeg"
  | "png"
  | "webp"
  | "avif"
  | "jxl"
  | "heic"
  | "tiff"
  | "gif"
  | "bmp"
  | "ico"
  | "icns"
  | "qoi"
  | "exr"
  | "pdf"
  | "raw"
  | "psd"
  | "svg"
  | "cur"
  | "tga"
  | "dds"
  | "pnm"
  | "hdr"
  | "jxr";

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
  /** Implemented by this build (independent of optional libraries being present). */
  writable: boolean;
  /** Output is reduced to a 256-color palette. */
  palette: boolean;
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
  frames: number;
  pages: number | null;
  renderedDpi: number | null;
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

export type UpscaleModel = "photo" | "illustration" | "lanczos";

export type UpscaleSettings = {
  factor: 2 | 3 | 4;
  model: UpscaleModel;
  /** 0–100: how much of what the AI model removed (noise, grain) stays removed. */
  denoise: number;
};

export type LookId =
  | "sakura"
  | "hanagasumi"
  | "shinryoku"
  | "ajisai"
  | "natsuzora"
  | "hanabi"
  | "momiji"
  | "akibare"
  | "yukigeshiki"
  | "fuyuNoAkari"
  | "ume"
  | "nanohana"
  | "kosame"
  | "hotaru"
  | "umi"
  | "yuuyake"
  | "ichou"
  | "tsukimi"
  | "hatsuhinode"
  | "sumie"
  | "custom";

/** A tint for shadows or highlights. */
export type ToneRecipe = {
  /** OKLab hue, degrees. */
  hue: number;
  /** 0–100. */
  amount: number;
};

/** One selective-color adjustment; a width of 0 marks an empty slot. */
export type BandRecipe = {
  /** Center hue (OKLab), degrees. */
  hue: number;
  /** Half-width, degrees: 0 (empty) or 10–120. */
  width: number;
  /** Hue rotation, degrees: −90–90. */
  shift: number;
  /** −100–100. */
  saturation: number;
  /** −100–100. */
  lightness: number;
};

/** A look broken down into its controls, in slider units (see Recipe in looks.rs). */
export type Recipe = {
  /** Hundredths of a stop. */
  exposure: number;
  contrast: number;
  fade: number;
  soften: number;
  temperature: number;
  tint: number;
  saturation: number;
  vibrance: number;
  cleanHighlights: number;
  shadows: ToneRecipe;
  highlights: ToneRecipe;
  bands: BandRecipe[];
};

export type LookSettings = {
  id: LookId;
  /** 0–100: how much of the look is applied. */
  strength: number;
  /** The user's edit of the look's controls; absent or null uses the look as it comes. */
  recipe?: Recipe | null;
};

/** A person to retouch: the face box and five landmarks (eyes, nose, mouth corners), in source pixels. */
export type Subject = {
  x: number;
  y: number;
  width: number;
  height: number;
  /** Absent for a face the user drew. */
  landmarks?: [number, number][] | null;
  score?: number;
};

/** Skin retouching, applied to the chosen people before the look. */
export type RetouchSettings = {
  /** 0–100 each. */
  smooth: number;
  texture: number;
  even: number;
  brighten: number;
  glow: number;
  /** −50…50. */
  warmth: number;
};

/** One photo's own look, retouch and frame, in place of the batch's. */
export type PhotoEdits = { look: LookSettings | null; retouch: RetouchSettings | null; frame: FrameSettings | null };

export type UpdateInfo = { current: string; latest: string; newer: boolean; url: string };

export type UpscalerStatus = { installed: boolean; available: boolean; gpus: string[]; reason: string | null };

export type ConvertSettings = {
  format: FormatId;
  lossless: boolean;
  quality: number;
  keepMetadata: boolean;
  stripGps: boolean;
  background: [number, number, number];
  verify: boolean;
  /** Skin retouching of the people in the photo, applied first. */
  retouch: RetouchSettings | null;
  /** A seasonal color look, applied before upscaling. */
  look: LookSettings | null;
  upscale: UpscaleSettings | null;
  /** Shrink so the long edge is at most this many pixels (after upscaling). Never enlarges. */
  maxEdge: number | null;
  /** Turn, flip, straighten and crop: after retouching, before the look. */
  frame: FrameSettings | null;
  /** More files saved from each photo: other formats, sizes or shapes, with the same edits. */
  variants: Variant[];
};

/** One more file saved from each photo. */
export type Variant = {
  /** Added to the file name: "{name}-{suffix}". */
  suffix: string;
  format: FormatId;
  lossless: boolean;
  /** 1–100; null is the format's default. */
  quality: number | null;
  /** The long edge at most; null keeps the full size. */
  maxEdge: number | null;
  /** Another shape (cropped, or filled with `fill`); null keeps the main framing. */
  aspect: [number, number] | null;
  fill: Fill | null;
};

export type VariantReport = {
  suffix: string;
  format: FormatId;
  /** null when skipped (the name was taken, or the format can't hold this photo). */
  output: string | null;
  bytesOut: number;
  warnings: Warning[];
  verify: VerifyReport | null;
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
  frames: [number, number] | null;
};

export type ConvertReport = {
  source: string;
  output: string | null;
  bytesIn: number;
  bytesOut: number;
  warnings: Warning[];
  verify: VerifyReport | null;
  elapsedMs: number;
  /** The other versions, in the order asked. */
  variants: VariantReport[];
};

export type UiError = { code: string; message: string; detail: string };

export type Stage = "reading" | "decoding" | "retouching" | "grading" | "upscaling" | "encoding" | "verifying" | "writing";

export type ItemState =
  | { state: "running"; stage: Stage; progress: number }
  | { state: "paused" }
  | { state: "done"; report: ConvertReport }
  | { state: "failed"; error: UiError }
  | { state: "cancelled" };

export type ItemEvent = { batchId: number; index: number; path: string } & ItemState;

export type BatchSummary = {
  batchId: number;
  done: number;
  skipped: number;
  failed: number;
  cancelled: number;
  elapsedMs: number;
};

export type DisplaySpace = "srgb" | "displayP3";

export type ViewInfo = { id: number; width: number; height: number; levels: number; tile: number; hdr: boolean };

export type ResultStats = { encoded: boolean; bytes: number | null; identical: boolean; psnr: number | null };

export type ResultView = { view: ViewInfo; stats: ResultStats };

/** Rust errors arrive as UiError; anything else (IPC failure) is wrapped to the same shape. */
export function toUiError(error: unknown): UiError {
  if (error && typeof error === "object" && "message" in error && "code" in error) return error as UiError;
  return { code: "internal", message: "Something went wrong inside Pictotoy.", detail: String(error) };
}

export const inDesktopApp = isTauri();

export const ipc = {
  listFormats: () => invoke<FormatEntry[]>("list_formats"),
  /** Waits for the start-up GPU probe (a second or two on first launch). */
  upscalerStatus: () => invoke<UpscalerStatus>("upscaler_status"),
  /** Paths for what the clipboard holds: copied files, or a copied picture saved as a PNG. */
  pasteClipboard: () => invoke<string[]>("paste_clipboard"),
  /** The app's only network call; made only when the user allows it. */
  checkForUpdate: () => invoke<UpdateInfo>("check_for_update"),
  expandPaths: (paths: string[]) => invoke<string[]>("expand_paths", { paths }),
  pathsExist: (paths: string[]) => invoke<boolean[]>("paths_exist", { paths }),
  /** The last session (see session.ts), kept in the app data folder. */
  loadSession: () => invoke<string | null>("load_session"),
  saveSession: (json: string) => invoke<void>("save_session", { json }),
  clearSession: () => invoke<void>("clear_session"),
  inspect: (path: string) => invoke<Inspection>("inspect", { path }),
  /** `edits` gives some files their own look and retouch. */
  plan: (paths: string[], settings: ConvertSettings, edits?: Record<string, PhotoEdits | null>) =>
    invoke<Record<string, Warning[]>>("plan", { paths, settings, edits: edits ?? null }),
  /** Preview bytes (JPEG or PNG with the source ICC profile embedded) as an object URL. */
  preview: async (path: string, maxEdge: number) => {
    const bytes = await invoke<ArrayBuffer>("preview", { path, maxEdge });
    const view = new Uint8Array(bytes);
    const type = view[0] === 0x89 ? "image/png" : "image/jpeg";
    return URL.createObjectURL(new Blob([view], { type }));
  },
  /** Previews for the look picker, as object URLs: the original, then each look in LOOKS order. */
  lookPreviews: async (path: string, edge: number) => {
    const bytes = new Uint8Array(await invoke<ArrayBuffer>("look_previews", { path, edge }));
    const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const urls: string[] = [];
    let at = 4;
    for (let i = 0; i < data.getUint32(0, true); i++) {
      const len = data.getUint32(at, true);
      urls.push(URL.createObjectURL(new Blob([bytes.slice(at + 4, at + 4 + len)], { type: "image/jpeg" })));
      at += 4 + len;
    }
    return urls;
  },
  /** Queues a batch and returns its id at once; progress arrives through the listeners below. */
  /** `subjects` names the people to retouch in some files; the others are detected. */
  /** `edits` gives some files their own look and retouch. */
  startBatch: (
    paths: string[],
    settings: ConvertSettings,
    output: OutputSettings,
    subjects?: Record<string, Subject[]>,
    edits?: Record<string, PhotoEdits>,
  ) => invoke<number>("start_batch", { paths, settings, output, subjects: subjects ?? null, edits: edits ?? null }),
  pauseBatch: (id: number) => invoke<void>("pause_batch", { id }),
  resumeBatch: (id: number) => invoke<void>("resume_batch", { id }),
  /** Cancels the whole batch, or only `paths` in it. */
  cancelBatch: (id: number, paths?: string[]) => invoke<void>("cancel_batch", { id, paths: paths ?? null }),
  openView: (path: string, space: DisplaySpace) => invoke<ViewInfo>("open_view", { path, space }),
  openResultView: (path: string, settings: ConvertSettings, space: DisplaySpace, subjects?: Subject[] | null) =>
    invoke<ResultView>("open_result_view", { path, settings, subjects: subjects ?? null, space }),
  /** The faces in a file, largest first. */
  detectFaces: (path: string) => invoke<Subject[]>("detect_faces", { path }),
  /** Watch a folder for new photos (null stops); the folder now watched. */
  watchFolder: (folder: string | null) => invoke<string | null>("watch_folder", { folder }),
  /** Files the app was asked to open from outside (Explorer) and hasn't taken yet. */
  takeOpened: () => invoke<string[]>("take_opened"),
  /** The sample photo, copied where its results can be saved; its path. */
  samplePhoto: () => invoke<string>("sample_photo"),
  /** Starts dragging files out of the window, with `image` (PNG bytes) under the pointer. */
  dragOut: (paths: string[], image: number[] | null) => invoke<void>("drag_out", { paths, image }),
  /** The centre of what stands out in a photo without faces (source pixels); null if nothing does. */
  findFocus: (path: string) => invoke<[number, number] | null>("find_focus", { path }),
  /** A preview of retouching on an open view; `full` works at full resolution (slower). */
  /** `ticket`: a newer one cancels older previews still running. */
  openRetouchView: (base: number, retouch: RetouchSettings, subjects: Subject[], color: boolean, full: boolean, space: DisplaySpace, ticket?: number) =>
    invoke<ViewInfo>("open_retouch_view", { base, retouch, subjects, color, full, space, ticket: ticket ?? null }),
  /** Width and height (u32 LE each), then raw RGBA. */
  /** Every look's controls: LOOKS in order, then Custom. */
  lookRecipes: () => invoke<Recipe[]>("look_recipes"),
  /** A live preview of a look on an open view; its tiles are graded as they're requested. */
  openLookView: (base: number, look: LookSettings, color: boolean, space: DisplaySpace) =>
    invoke<ViewInfo>("open_look_view", { base, look, color, space }),
  /** A look as a 3D table for the GPU preview: f32 RGB, 65³. */
  /** The look's table for the GPU preview; `draft` is the smaller one shown while a slider moves. */
  lookLut: (look: LookSettings, color: boolean, space: DisplaySpace, draft = false) =>
    invoke<ArrayBuffer>("look_lut", { look, color, space, draft }),
  /** The test colors for the GPU check, RGBA. */
  lutProbe: () => invoke<ArrayBuffer>("lut_probe"),
  /** ΔE2000 between the GPU's rendering of the probe and the CPU's. */
  checkGpuLook: (look: LookSettings, color: boolean, space: DisplaySpace, gpu: number[]) =>
    invoke<{ p99: number; max: number }>("check_gpu_look", { look, color, space, gpu }),
  viewTile: (id: number, level: number, x: number, y: number) => invoke<ArrayBuffer>("view_tile", { id, level, x, y }),
  onBatchItem: (handler: (event: ItemEvent) => void): Promise<UnlistenFn> =>
    listen<ItemEvent>("batch://item", (event) => handler(event.payload)),
  onBatchFinished: (handler: (summary: BatchSummary) => void): Promise<UnlistenFn> =>
    listen<BatchSummary>("batch://finished", (event) => handler(event.payload)),
};
