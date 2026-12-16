import type { MutableRefObject } from "react";
import type { ViewerControls } from "./Viewer";

/** The canvas viewer's zoom controls, for the command palette and menus. Null while no image is shown. */
export const viewerControls: MutableRefObject<ViewerControls | null> = { current: null };
