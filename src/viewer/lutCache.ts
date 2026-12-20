import { useSyncExternalStore } from "react";
import { ipc, type LookSettings } from "../ipc";
import { GpuLook, gpuAvailable, type GpuLut } from "./gpuLook";
import { canvasColorSpace, displaySpace } from "./tiles";

/**
 * The looks' 3D tables for the GPU preview, baked in Rust and kept for a while: switching back
 * to a look, or moving its strength, never waits for Rust. Requests for the same table share
 * one bake; a table nobody wants any more is simply not used (see `useGpuLut`).
 */

/** About 3.3 MB each at 65³. */
const LIMIT = 8;
const cache = new Map<string, GpuLut>();
const inflight = new Map<string, Promise<GpuLut>>();

/** Strength isn't part of the table: the GPU mixes it in. */
export const lutKey = (look: LookSettings, color: boolean) => JSON.stringify([look.id, look.recipe ?? null, color, displaySpace]);

export function cachedLut(key: string): GpuLut | null {
  const lut = cache.get(key);
  if (!lut) return null;
  // Most recently used last.
  cache.delete(key);
  cache.set(key, lut);
  return lut;
}

/** Rendering errors of the draft table are within the same ΔE2000 limit (see lut.rs). */
export function loadLut(look: LookSettings, color: boolean, draft = false): Promise<GpuLut> {
  const key = draft ? `${lutKey(look, color)}|draft` : lutKey(look, color);
  const hit = cachedLut(key);
  if (hit) return Promise.resolve(hit);
  const pending = inflight.get(key);
  if (pending) return pending;
  const request = ipc
    .lookLut(look, color, displaySpace, draft)
    .then((buffer) => {
      const data = new Float32Array(buffer);
      const size = Math.round(Math.cbrt(data.length / 3));
      const lut: GpuLut = { data, size, key };
      cache.set(key, lut);
      while (cache.size > LIMIT) cache.delete(cache.keys().next().value!);
      return lut;
    })
    .finally(() => inflight.delete(key));
  inflight.set(key, request);
  return request;
}

// ---- the run-time check ----------------------------------------------------------------------

export type GpuCheck = { state: "unchecked" | "checking" } | { state: "passed" | "failed"; p99: number; max: number } | { state: "error"; message: string };

let check: GpuCheck = { state: "unchecked" };
const listeners = new Set<() => void>();
const setCheck = (c: GpuCheck) => {
  check = c;
  listeners.forEach((l) => l());
};

/** ΔE2000 p99 allowed between the GPU preview and the CPU (the conversion's own math). */
export const GPU_DELTA_E_P99 = 1.0;

/**
 * Render Rust's test colors through this GPU with `look` and have Rust compare them with its
 * own result. Run once, with the first look shown; when the GPU is off by more than ΔE2000 1.0
 * at the 99th percentile, the preview goes back to grading on the CPU.
 */
export async function checkGpu(look: LookSettings, color: boolean, lut: GpuLut) {
  if (check.state !== "unchecked") return;
  setCheck({ state: "checking" });
  try {
    const probe = new Uint8ClampedArray(await ipc.lutProbe());
    const side = Math.round(Math.sqrt(probe.length / 4));
    const canvas = document.createElement("canvas");
    canvas.width = side;
    canvas.height = side;
    const gpu = new GpuLook(canvas);
    try {
      gpu.setSource(new ImageData(probe, side, side, { colorSpace: canvasColorSpace }));
      // No dither: the CPU side is compared without it too.
      gpu.render({ lut, strength: look.strength / 100 }, false);
      const pixels = gpu.read(side, side);
      const result = await ipc.checkGpuLook(look, color, displaySpace, Array.from(pixels));
      setCheck({ state: result.p99 <= GPU_DELTA_E_P99 ? "passed" : "failed", ...result });
      if (result.p99 > GPU_DELTA_E_P99) console.warn(`GPU look preview off by ΔE2000 p99 ${result.p99.toFixed(2)}: grading on the CPU instead`);
    } finally {
      gpu.dispose();
    }
  } catch (error) {
    setCheck({ state: "error", message: String(error) });
  }
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

export const useGpuCheck = () => useSyncExternalStore(subscribe, () => check);
export const gpuCheckNow = () => check;

/** Whether looks may be previewed on the GPU: it's there and hasn't failed its check. */
export const gpuUsable = (c: GpuCheck) => gpuAvailable && c.state !== "failed" && c.state !== "error";
