// WCAG AA for the chrome, in the light and the dark theme: the color pairs the panels, goal
// cards, restore prompt and shortcuts overlay use, computed from the tokens in index.css.
import { describe, expect, it } from "vitest";
// @ts-expect-error no @types/node in this project
import { readFileSync } from "node:fs";

const css: string = readFileSync(new URL("./index.css", import.meta.url), "utf8");

type Theme = Record<string, string>;

function tokens(block: string): Theme {
  const out: Theme = {};
  for (const m of block.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})\b/gi)) out[m[1]] = m[2].toLowerCase();
  return out;
}

const light = tokens(css.slice(0, css.indexOf("@media (prefers-color-scheme: dark)")));
const darkBlock = css.slice(css.indexOf("@media (prefers-color-scheme: dark)"));
const dark = { ...light, ...tokens(darkBlock.slice(0, darkBlock.indexOf("color-scheme: dark;"))) };

const channel = (v: number) => {
  const c = v / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};
const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
const luminance = (hex: string) => {
  const [r, g, b] = rgb(hex).map(channel);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
export const contrast = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};
/** `a` over `b` at `percent`% (as color-mix in srgb). */
const mix = (a: string, percent: number, b: string) => {
  const [x, y] = [rgb(a), rgb(b)];
  return `#${x.map((v, i) => Math.round((v * percent + y[i] * (100 - percent)) / 100).toString(16).padStart(2, "0")).join("")}`;
};

// The semantic names as index.css maps them.
function roles(t: Theme) {
  const panel = t["gray-0"];
  return {
    panel,
    app: t["gray-50"],
    muted: t["gray-100"],
    selected: mix(t.accent, 9, panel),
    primary: t["gray-900"],
    secondary: t["gray-600"],
    tertiary: t["gray-500"],
    accentStrong: t["accent-strong"],
    accent: t.accent,
    accentContrast: t["accent-contrast"],
    focus: t["focus-ring"],
    borderStrong: t["gray-300"],
  };
}

describe.each([
  ["light", light],
  ["dark", dark],
])("the %s theme", (_name, theme) => {
  const r = roles(theme);
  const text: [string, string, string][] = [
    ["body text on panels", r.primary, r.panel],
    ["hints on panels", r.secondary, r.panel],
    ["hints on the app background", r.secondary, r.app],
    ["goal lines on a picked card", r.secondary, r.selected],
    ["goal summary", r.secondary, r.muted],
    ["unavailable goals", r.tertiary, r.panel],
    ["links and More options", r.accentStrong, r.panel],
    ["the Convert and Restore buttons", r.accentContrast, r.accent],
    ["keys in the shortcuts list", r.secondary, r.panel],
  ];
  it.each(text)("%s reach 4.5:1", (_what, fg, bg) => {
    expect(contrast(fg, bg)).toBeGreaterThanOrEqual(4.5);
  });

  const ui: [string, string, string][] = [
    ["the focus ring", r.focus, r.panel],
    ["a picked goal card's border", r.accentStrong, r.panel],
  ];
  it.each(ui)("%s reaches 3:1", (_what, fg, bg) => {
    expect(contrast(fg, bg)).toBeGreaterThanOrEqual(3);
  });
});

it("reads both themes from index.css", () => {
  expect(light["gray-0"]).toBe("#fffcf7");
  expect(dark["gray-0"]).toBe("#23211d");
  expect(contrast("#000000", "#ffffff")).toBeCloseTo(21);
});
