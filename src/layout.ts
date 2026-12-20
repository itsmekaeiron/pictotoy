// How the window is laid out (queue collapsed, inspector width, "More options" open, a goal
// picked once), shared by the panels and remembered between runs.
import { create } from "zustand";
import { clampInspector, layoutChoice, rememberChoices, type Layout } from "./choices";

type LayoutStore = Layout & {
  set: (patch: Partial<Layout>) => void;
};

export const useLayout = create<LayoutStore>((set) => ({
  ...layoutChoice(),
  set: (patch) => {
    const next = patch.inspectorWidth === undefined ? patch : { ...patch, inspectorWidth: clampInspector(patch.inspectorWidth) };
    set(next);
    rememberChoices({ layout: next });
  },
}));
