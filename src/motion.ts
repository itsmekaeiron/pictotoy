import { useReducedMotion, type Transition } from "motion/react";

/**
 * The only motion tokens in the app. UI motion is spring-based so it is always interruptible
 * and never waits on a fixed duration.
 */
export const springs = {
  /** Direct manipulation and small controls: hovers, toggles, list inserts/removals. */
  snappy: { type: "spring", stiffness: 500, damping: 35 },
  /** Panels and layout changes. */
  smooth: { type: "spring", stiffness: 260, damping: 30 },
  /** Large surfaces and settling after a gesture. */
  gentle: { type: "spring", stiffness: 170, damping: 26 },
  /**
   * The Totoy's wobble: under-damped, so it overshoots and settles. Only for moments (a file
   * lands, a batch finishes, a preset is saved), always from `WOBBLE_FROM` back to 0°.
   */
  wobble: { type: "spring", stiffness: 420, damping: 12 },
} as const satisfies Record<string, Transition>;

/** The logo's tilt, in degrees: where a wobble starts. */
export const WOBBLE_FROM = -8;

export type SpringName = keyof typeof springs;

const instant: Transition = { duration: 0 };

/**
 * Returns the named spring, or an instant transition when the user prefers reduced motion.
 */
export function useSpring(name: SpringName): Transition {
  return useReducedMotion() ? instant : springs[name];
}
