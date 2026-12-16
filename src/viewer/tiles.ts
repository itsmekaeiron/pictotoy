import { ipc, toUiError, type DisplaySpace } from "../ipc";

/**
 * The color space the canvas draws in. Display P3 when the screen and the webview both support
 * it, so wide-gamut photos aren't clipped to sRGB; Rust converts every tile into this space.
 */
export const displaySpace: DisplaySpace = (() => {
  try {
    if (!matchMedia("(color-gamut: p3)").matches) return "srgb";
    new ImageData(1, 1, { colorSpace: "display-p3" });
    const ctx = document.createElement("canvas").getContext("2d", { colorSpace: "display-p3" });
    return ctx?.getContextAttributes().colorSpace === "display-p3" ? "displayP3" : "srgb";
  } catch {
    return "srgb";
  }
})();

export const canvasColorSpace: PredefinedColorSpace = displaySpace === "displayP3" ? "display-p3" : "srgb";

export type TileRef = { view: number; level: number; x: number; y: number };

const keyOf = (t: TileRef) => `${t.view}/${t.level}/${t.x}/${t.y}`;

/**
 * Decoded tiles as GPU-ready bitmaps, least recently used evicted first. Requests are limited
 * to a few at a time and the queue is replaced on every frame, so panning quickly never leaves
 * a backlog of tiles that have already scrolled away.
 */
export class TileStore {
  private cache = new Map<string, ImageBitmap>();
  private inflight = new Set<string>();
  private queue: TileRef[] = [];

  constructor(
    private readonly onLoad: () => void,
    private readonly onExpired: (view: number) => void,
    private readonly limit = 600,
    private readonly concurrency = 6,
  ) {}

  get(tile: TileRef): ImageBitmap | undefined {
    const key = keyOf(tile);
    const bitmap = this.cache.get(key);
    if (bitmap) {
      this.cache.delete(key);
      this.cache.set(key, bitmap);
    }
    return bitmap;
  }

  /** The tiles the current frame is missing, most important first. */
  request(tiles: TileRef[]) {
    this.queue = tiles.filter((t) => !this.inflight.has(keyOf(t)));
    this.pump();
  }

  /** Drop every tile of views that are no longer shown. */
  retain(views: number[]) {
    for (const [key, bitmap] of this.cache) {
      if (!views.includes(Number(key.split("/")[0]))) {
        bitmap.close();
        this.cache.delete(key);
      }
    }
  }

  dispose() {
    this.queue = [];
    this.retain([]);
  }

  private pump() {
    while (this.inflight.size < this.concurrency && this.queue.length > 0) {
      const tile = this.queue.shift()!;
      const key = keyOf(tile);
      if (this.cache.has(key)) continue;
      this.inflight.add(key);
      void this.load(tile, key).finally(() => {
        this.inflight.delete(key);
        this.pump();
      });
    }
  }

  private async load(tile: TileRef, key: string) {
    try {
      const buffer = await ipc.viewTile(tile.view, tile.level, tile.x, tile.y);
      const header = new DataView(buffer, 0, 8);
      const width = header.getUint32(0, true);
      const height = header.getUint32(4, true);
      if (width === 0 || height === 0) return;
      const pixels = new Uint8ClampedArray(buffer, 8, width * height * 4);
      const bitmap = await createImageBitmap(new ImageData(pixels, width, height, { colorSpace: canvasColorSpace }));
      this.cache.set(key, bitmap);
      while (this.cache.size > this.limit) {
        const [oldest, old] = this.cache.entries().next().value!;
        old.close();
        this.cache.delete(oldest);
      }
      this.onLoad();
    } catch (error) {
      if (toUiError(error).code === "viewExpired") this.onExpired(tile.view);
      else console.warn("Pictotoy: tile failed to load", tile, error);
    }
  }
}
