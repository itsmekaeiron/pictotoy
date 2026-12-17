// Seasonal looks: names and descriptions for the picker. The grades themselves live in Rust
// (src-tauri/src/looks.rs); the ids must match its LookId.
import type { LookId } from "./ipc";

export type SeasonId = "spring" | "rainy" | "summer" | "autumn" | "winter";

export type Season = { id: SeasonId; name: string; kanji: string; months: string };

export const SEASONS: Season[] = [
  { id: "spring", name: "Spring", kanji: "春", months: "March to May" },
  { id: "rainy", name: "Early summer and rainy season", kanji: "梅雨", months: "May to July" },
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
];

export const lookById = (id: LookId) => LOOKS.find((l) => l.id === id)!;

/** Japan's season for a date: where the look picker opens when no look is chosen. */
export function currentSeason(date = new Date()): SeasonId {
  const m = date.getMonth() + 1;
  if (m >= 3 && m <= 4) return "spring";
  if (m >= 5 && m <= 6) return "rainy";
  if (m >= 7 && m <= 8) return "summer";
  if (m >= 9 && m <= 11) return "autumn";
  return "winter";
}
