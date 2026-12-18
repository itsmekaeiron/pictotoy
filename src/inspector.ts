// Which inspector tab is showing: shared so the command palette and footer can switch it.
import { create } from "zustand";

export type InspectorTab = "convert" | "frame" | "look" | "retouch" | "details";

export const useInspectorTab = create<{
  tab: InspectorTab;
  /** The tab before this one, to go back to (leaving the Frame tab with Enter or Esc). */
  back: InspectorTab;
  setTab: (tab: InspectorTab) => void;
  /** Drawing a box on the photo around a face the detector missed. */
  drawing: boolean;
  setDrawing: (drawing: boolean) => void;
}>((set) => ({
  tab: "convert",
  back: "convert",
  setTab: (tab) => set((s) => ({ tab, back: tab === s.tab ? s.back : s.tab, drawing: tab === "retouch" ? s.drawing : false })),
  drawing: false,
  setDrawing: (drawing) => set({ drawing }),
}));
