// Looks: names and descriptions for the picker, and what the controls of the editor mean. The grades themselves live in Rust
// (src-tauri/src/looks.rs); the ids must match its LookId.
import type { BandRecipe, LookId } from "./ipc";

export type SeasonId = "spring" | "rainy" | "summer" | "autumn" | "winter";

export type Season = { id: SeasonId; name: string; kanji: string; months: string };

export const SEASONS: Season[] = [
  { id: "spring", name: "Spring", kanji: "春", months: "March to May" },
  { id: "rainy", name: "Rainy season", kanji: "梅雨", months: "May to July" },
  { id: "summer", name: "Summer", kanji: "夏", months: "July and August" },
  { id: "autumn", name: "Autumn", kanji: "秋", months: "September to November" },
  { id: "winter", name: "Winter", kanji: "冬", months: "December to February" },
];

export type Look = {
  id: LookId;
  season: SeasonId;
  name: string;
  kanji: string;
  /** What the name means. */
  meaning: string;
  description: string;
  /** Shown when there's no image to preview: shadow, middle, highlight. */
  swatch: [string, string, string];
};

/** In the order the Rust previews come back (looks::ALL). */
export const LOOKS: Look[] = [
  {
    id: "sakura",
    season: "spring",
    name: "Sakura",
    kanji: "桜",
    meaning: "Cherry blossom",
    description: "Airy and bright. Blossoms turn soft pink, contrast is gentle and greens stay calm.",
    swatch: ["#5d6a5a", "#e7a9ba", "#fbeef1"],
  },
  {
    id: "hanagasumi",
    season: "spring",
    name: "Hanagasumi",
    kanji: "花霞",
    meaning: "Blossom haze",
    description: "Soft pastels with faded blacks and pale highlights, like blossoms seen through spring haze.",
    swatch: ["#7d7484", "#d9bcc8", "#f4eef0"],
  },
  {
    id: "ume",
    season: "spring",
    name: "Ume",
    kanji: "梅",
    meaning: "Plum blossom",
    description: "Crisp early-spring air. Blossoms turn a deep magenta-pink, greens hold back, whites stay clean.",
    swatch: ["#3f3a4f","#c8487a","#f6e9ef"],
  },
  {
    id: "nanohana",
    season: "spring",
    name: "Nanohana",
    kanji: "菜の花",
    meaning: "Rapeseed",
    description: "Sunny and warm. Yellows glow, fresh greens brighten and the sky turns a clear blue.",
    swatch: ["#2f4a6e","#e9c62a","#f8f4d8"],
  },
  {
    id: "shinryoku",
    season: "rainy",
    name: "Shinryoku",
    kanji: "新緑",
    meaning: "Fresh green",
    description: "Clear and luminous. Young May leaves glow yellow-green under clean skies.",
    swatch: ["#2f5236", "#8cc152", "#eef6dc"],
  },
  {
    id: "ajisai",
    season: "rainy",
    name: "Ajisai",
    kanji: "紫陽花",
    meaning: "Hydrangea",
    description: "Cool and moody, for the June rain. Blues and violets deepen over teal shadows.",
    swatch: ["#23404a", "#7a7fc9", "#dfe3f1"],
  },
  {
    id: "kosame",
    season: "rainy",
    name: "Kosame",
    kanji: "小雨",
    meaning: "Light rain",
    description: "Soft gray-teal light, low contrast and quiet colors, like a damp, cool afternoon.",
    swatch: ["#3a4e51","#8ea3a3","#e6eceb"],
  },
  {
    id: "hotaru",
    season: "rainy",
    name: "Hotaru",
    kanji: "蛍",
    meaning: "Fireflies",
    description: "Dusk by a stream. A dark teal night with small yellow-green glows and deep contrast.",
    swatch: ["#0f2427","#2f5a4f","#d6e86a"],
  },
  {
    id: "natsuzora",
    season: "summer",
    name: "Natsuzora",
    kanji: "夏空",
    meaning: "Summer sky",
    description: "Bright and crisp. Skies deepen to a clear blue, the sea turns turquoise, skin stays natural.",
    swatch: ["#1c3f73", "#2f9fd8", "#f3f1e6"],
  },
  {
    id: "hanabi",
    season: "summer",
    name: "Hanabi",
    kanji: "花火",
    meaning: "Fireworks",
    description: "Summer nights and festival lanterns. Blue-black shadows and warm, glowing lights.",
    swatch: ["#10142b", "#c2452f", "#ffd27a"],
  },
  {
    id: "umi",
    season: "summer",
    name: "Umi",
    kanji: "海",
    meaning: "The sea",
    description: "Airy and bright. Turquoise water, sun-bleached sand and a light summer haze.",
    swatch: ["#1d5a6b","#33b7c4","#f6efdc"],
  },
  {
    id: "yuuyake",
    season: "summer",
    name: "Yūyake",
    kanji: "夕焼け",
    meaning: "Sunset glow",
    description: "A warm orange and rose glow over soft violet shadows.",
    swatch: ["#3b2a4f","#e0703f","#ffd1a1"],
  },
  {
    id: "momiji",
    season: "autumn",
    name: "Momiji",
    kanji: "紅葉",
    meaning: "Autumn leaves",
    description: "Maple reds and ginkgo golds turn rich and warm, greens fade toward olive.",
    swatch: ["#4a2a1c", "#c8442a", "#f1c34f"],
  },
  {
    id: "akibare",
    season: "autumn",
    name: "Akibare",
    kanji: "秋晴れ",
    meaning: "Clear skies",
    description: "Golden, low-angled light and mellow contrast, warm highlights over cool shadows.",
    swatch: ["#3d4457", "#c99a5b", "#f7e7c4"],
  },
  {
    id: "ichou",
    season: "autumn",
    name: "Ichō",
    kanji: "銀杏",
    meaning: "Ginkgo gold",
    description: "Ginkgo trees turned gold. Luminous yellows, soft warm light, greens faded to olive.",
    swatch: ["#4a4125","#e2b72c","#fbf0c8"],
  },
  {
    id: "tsukimi",
    season: "autumn",
    name: "Tsukimi",
    kanji: "月見",
    meaning: "Moon viewing",
    description: "An autumn night. Deep indigo shadows, pale gold moonlight and quiet colors.",
    swatch: ["#161b3a","#4b4f7c","#f1dea0"],
  },
  {
    id: "yukigeshiki",
    season: "winter",
    name: "Yukigeshiki",
    kanji: "雪景色",
    meaning: "Snowscape",
    description: "Clean, bright whites with cool blue shadows and quiet, muted colors.",
    swatch: ["#34465e", "#a9b8cc", "#f7f9fb"],
  },
  {
    id: "fuyuNoAkari",
    season: "winter",
    name: "Fuyu no Akari",
    kanji: "冬の灯",
    meaning: "Winter lights",
    description: "Illuminations and warm windows on long nights, glowing against cool blue shadows.",
    swatch: ["#14203a", "#4b5f8a", "#ffc96b"],
  },
  {
    id: "hatsuhinode",
    season: "winter",
    name: "Hatsuhinode",
    kanji: "初日の出",
    meaning: "First sunrise",
    description: "The first sunrise of the year. Gold and rose light over deep blue shadows, crisp and clear.",
    swatch: ["#1b2a4e","#e78a5c","#ffe0a8"],
  },
  {
    id: "sumie",
    season: "winter",
    name: "Sumi-e",
    kanji: "墨絵",
    meaning: "Ink painting",
    description: "Black and white, with soft paper whites and cool ink shadows.",
    swatch: ["#1d1f22","#7c7d7e","#f3efe6"],
  },
];

/** A neutral start for the user's own grade: every control at rest. Not in LOOKS (no preview). */
export const CUSTOM_LOOK: Look = {
  id: "custom",
  season: "spring",
  name: "Custom",
  kanji: "自分",
  meaning: "Your own",
  description: "Start from the original and build your own look with the controls below.",
  swatch: ["#3a3a38", "#8f8f8a", "#ecebe6"],
};

export const lookById = (id: LookId) => (id === "custom" ? CUSTOM_LOOK : LOOKS.find((l) => l.id === id)!);

/** The plain-language name of an OKLab hue, for selective-color rows. */
export function hueName(hue: number) {
  const h = ((hue % 360) + 360) % 360;
  const names: [number, string][] = [
    [40, "Reds"],
    [75, "Oranges"],
    [120, "Yellows"],
    [165, "Greens"],
    [225, "Aquas"],
    [280, "Blues"],
    [322, "Purples"],
    [360, "Pinks"],
  ];
  if (h < 10) return "Pinks";
  return names.find(([end]) => h < end)![1];
}

/** A CSS color showing an OKLab hue (as the selective-color and tint controls see it). */
export const hueColor = (hue: number, chroma = 0.15, lightness = 0.72) => `oklch(${lightness} ${chroma} ${hue})`;

/** A track gradient across all hues. */
export const HUE_TRACK = `linear-gradient(to right, ${Array.from({ length: 13 }, (_, i) => hueColor(i * 30)).join(", ")})`;

/** An empty selective-color slot. */
export const EMPTY_BAND: BandRecipe = { hue: 0, width: 0, shift: 0, saturation: 0, lightness: 0 };

/** Japan's season for a date: where the look picker opens when no look is chosen. */
export function currentSeason(date = new Date()): SeasonId {
  const m = date.getMonth() + 1;
  if (m >= 3 && m <= 4) return "spring";
  if (m >= 5 && m <= 6) return "rainy";
  if (m >= 7 && m <= 8) return "summer";
  if (m >= 9 && m <= 11) return "autumn";
  return "winter";
}
