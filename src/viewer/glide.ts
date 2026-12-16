import type { MotionValue } from "motion/react";

export type Spring = { stiffness: number; damping: number };

export type GlideOptions = {
  /** Units per second at release. */
  velocity: number;
  min: number;
  max: number;
  /** Pulls the value back once it is past an edge. */
  spring: Spring;
  /** Momentum decay time constant in seconds: how far a fling carries. */
  timeConstant?: number;
  /** Below this speed (units/s) and distance from rest, the glide ends. */
  restSpeed?: number;
  restDelta?: number;
};

/**
 * Momentum with rubber-band edges: inside [min, max] the velocity decays exponentially; past an
 * edge a spring pulls the value back. Starts even with zero velocity, so a value released out of
 * bounds always returns. (Motion skips animations whose start and end keyframes are equal, which
 * is exactly the out-of-bounds, zero-velocity release.) Returns a function that stops it.
 */
export function glide(mv: MotionValue<number>, o: GlideOptions): () => void {
  const tau = o.timeConstant ?? 0.325;
  const restSpeed = o.restSpeed ?? 2;
  const restDelta = o.restDelta ?? 0.5;
  let value = mv.get();
  let velocity = o.velocity;
  let last = performance.now();
  let raf = 0;

  const step = (now: number) => {
    const dt = Math.min((now - last) / 1000, 1 / 30);
    last = now;
    // Integrate in small sub-steps so a stiff spring stays stable at low frame rates.
    for (let t = 0; t < dt; t += 1 / 240) {
      const h = Math.min(1 / 240, dt - t);
      const edge = value < o.min ? o.min : value > o.max ? o.max : null;
      if (edge === null) {
        velocity *= Math.exp(-h / tau);
      } else {
        velocity += (-o.spring.stiffness * (value - edge) - o.spring.damping * velocity) * h;
      }
      value += velocity * h;
    }
    const edge = value < o.min ? o.min : value > o.max ? o.max : null;
    const resting = Math.abs(velocity) < restSpeed;
    if (resting && (edge === null || Math.abs(value - edge) < restDelta)) {
      mv.set(edge ?? value);
      raf = 0;
      return;
    }
    mv.set(value);
    raf = requestAnimationFrame(step);
  };

  raf = requestAnimationFrame(step);
  return () => {
    if (raf) cancelAnimationFrame(raf);
    raf = 0;
  };
}
