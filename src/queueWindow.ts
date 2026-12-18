/** Past this many files the queue renders only the rows on screen (plus a few). */
export const QUEUE_WINDOW_MIN = 60;
export const QUEUE_OVERSCAN = 6;

/**
 * The rows of a long queue to render: those between `top` and `top + height` (scroll position
 * and viewport, px), `overscan` more each side, given every row takes `pitch` px. `null` when
 * the queue is short enough to render whole.
 */
export function queueWindow(count: number, top: number, height: number, pitch: number, overscan = QUEUE_OVERSCAN) {
  if (count <= QUEUE_WINDOW_MIN || pitch <= 0) return null;
  const start = Math.min(count, Math.max(0, Math.floor(top / pitch) - overscan));
  const end = Math.max(start, Math.min(count, Math.ceil((top + height) / pitch) + overscan));
  return { start, end, padTop: start * pitch, padBottom: (count - end) * pitch };
}

/** Where to scroll so row `index` is fully visible (unchanged if it already is). */
export function revealTop(index: number, top: number, height: number, pitch: number) {
  const y = index * pitch;
  if (y < top) return y;
  if (y + pitch > top + height) return y + pitch - height;
  return top;
}
