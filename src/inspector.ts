// Which inspector tab is showing: shared so the command palette and footer can switch it.
import { create } from "zustand";

export type InspectorTab = "convert" | "look" | "details";

export const useInspectorTab = create<{ tab: InspectorTab; setTab: (tab: InspectorTab) => void }>((set) => ({
  tab: "convert",
  setTab: (tab) => set({ tab }),
}));
