// The sample photo: something to try Pictotoy on before using your own photos.
import { Image as ImageIcon, X } from "lucide-react";
import { useState } from "react";
import { readChoices, rememberChoices } from "./choices";
import { useInspectorTab } from "./inspector";
import { ipc } from "./ipc";
import { useWorkspaceStore } from "./store";

/** The sample's copy, wherever Pictures is: …/Pictotoy/Sample/Lake Khovsgol.jpg. */
export const isSample = (path: string | undefined) => !!path && /[\\/]Pictotoy[\\/]Sample[\\/]Lake Khovsgol\.jpg$/i.test(path);

export async function addSample() {
  const store = useWorkspaceStore.getState();
  try {
    const path = await ipc.samplePhoto();
    await store.addPaths([path], { label: "Add the sample photo", exact: true });
    const item = useWorkspaceStore.getState().items.find((i) => i.path === path);
    if (item) useWorkspaceStore.getState().selectItem(item.id);
  } catch {
    store.notify("The sample photo couldn't be opened.");
  }
}

/** On the welcome screen. */
export function SampleButton() {
  return (
    <button className="link-button sample-button" type="button" onClick={() => void addSample()}>
      <ImageIcon size={14} aria-hidden="true" />
      No photo at hand? Try the sample
    </button>
  );
}

/** Over the photo while the sample is shown, until it's dismissed once. */
export function SampleTip() {
  const shown = useWorkspaceStore((s) => isSample(s.items.find((i) => i.id === s.selectedId)?.path));
  const [seen, setSeen] = useState(() => !!readChoices().sampleTipSeen);
  const setTab = useInspectorTab((s) => s.setTab);
  if (!shown || seen) return null;
  const dismiss = () => {
    rememberChoices({ sampleTipSeen: true });
    setSeen(true);
  };
  return (
    // Inside the viewer: its own clicks, not a pan of the photo.
    <aside className="sample-tip" aria-label="About the sample photo" onPointerDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      <p>
        <strong>A photo to play with.</strong> Try a look, a new shape with a blurred fill, or AI upscaling, then press Convert. Nothing
        here changes the photo itself.
      </p>
      <p className="sample-credit">Lake Khövsgöl, Mongolia, by Bernard Gagnon (CC0).</p>
      <div className="sample-tip-actions">
        <button type="button" className="text-button" onClick={() => setTab("look")}>
          Looks
        </button>
        <button type="button" className="text-button" onClick={() => setTab("frame")}>
          Frame
        </button>
        <button type="button" className="icon-button" aria-label="Close the tip" title="Close" onClick={dismiss}>
          <X size={14} aria-hidden="true" />
        </button>
      </div>
    </aside>
  );
}
