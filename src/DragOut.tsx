// Dragging converted files out of the window: to a folder, a chat, another app.
import { useRef } from "react";
import { revealFile } from "./CommandPalette";
import { ipc } from "./ipc";
import { isSelected, selectionOf } from "./selection";
import { useWorkspaceStore, type QueueItem } from "./store";

type Row = Pick<QueueItem, "id" | "status" | "report">;

/** The converted files a drag from `id` carries: the selection's, when `id` is in it. */
export function dragOutPaths(s: { items: Row[]; selectedId: string | null; selectedIds: string[] }, id: string): string[] {
  // The main file and every other version saved.
  const outputs = (i: Row | undefined): string[] =>
    i?.status === "done" && i.report ? [i.report.output, ...(i.report.variants ?? []).map((v) => v.output)].filter((p): p is string => !!p) : [];
  const own = outputs(s.items.find((i) => i.id === id));
  if (!own.length) return [];
  if (!isSelected(s, id)) return own;
  return selectionOf(s).flatMap(outputs);
}

// While our own files are being dragged, drops on the window are ignored (they'd be added back).
let activeSince: number | null = null;
let endedAt: number | null = null;
let listening = false;

/**
 * Whether a drop now is our own drag coming back: one under way, or one that has just ended.
 * A drop on our own window reaches us after the end does (it waits behind the drag in the
 * event loop), so the end keeps counting for a moment.
 */
export function ownDrop(since: number | null, ended: number | null, now: number) {
  // A drag never lasts this long; if the end was missed, don't block drops for good.
  if (since !== null) return now - since < 120_000;
  return ended !== null && now - ended < 1_000;
}

/** Whether a drag out of the window is under way, or its drop may still be arriving. */
export function draggingOut() {
  return ownDrop(activeSince, endedAt, performance.now());
}

async function listenForEnd() {
  if (listening) return;
  listening = true;
  try {
    const { listen } = await import("@tauri-apps/api/event");
    await listen("drag-out-ended", () => {
      activeSince = null;
      endedAt = performance.now();
    });
  } catch {
    listening = false;
  }
}

/** A small PNG of the photo for under the pointer. */
async function dragImage(url: string | undefined): Promise<number[] | null> {
  if (!url) return null;
  const img = new Image();
  img.src = url;
  await img.decode();
  const k = Math.min(1, 96 / Math.max(img.naturalWidth, img.naturalHeight, 1));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(img.naturalWidth * k));
  canvas.height = Math.max(1, Math.round(img.naturalHeight * k));
  canvas.getContext("2d")?.drawImage(img, 0, 0, canvas.width, canvas.height);
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  return blob ? Array.from(new Uint8Array(await blob.arrayBuffer())) : null;
}

export async function startDragOut(paths: string[], image: number[] | null) {
  if (!paths.length) return;
  await listenForEnd();
  activeSince = performance.now();
  try {
    await ipc.dragOut(paths, image);
  } catch {
    activeSince = null;
    useWorkspaceStore.getState().notify("The converted file isn't there any more.");
  }
}

/** On a converted photo's row: drag it out, or click to show it in its folder. */
export function DragOutChip({ item }: { item: QueueItem }) {
  const down = useRef<{ x: number; y: number } | null>(null);
  const image = useRef<number[] | null>(null);
  const output = item.status === "done" ? item.report?.output : undefined;
  if (!output) return null;
  const ext = (output.split(".").pop() ?? "").toUpperCase();
  return (
    <button
      type="button"
      className="drag-out"
      title="Drag the converted file to a folder or another app. Click to show it in its folder."
      aria-label={`Converted ${ext} file: show in folder`}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        // Not a reorder of the queue.
        e.stopPropagation();
        down.current = { x: e.clientX, y: e.clientY };
        image.current = null;
        void dragImage(item.thumbUrl)
          .then((bytes) => (image.current = bytes))
          .catch(() => undefined);
      }}
      onPointerMove={(e) => {
        const d = down.current;
        if (!d || Math.hypot(e.clientX - d.x, e.clientY - d.y) < 5) return;
        down.current = null;
        void startDragOut(dragOutPaths(useWorkspaceStore.getState(), item.id), image.current);
      }}
      onPointerUp={() => (down.current = null)}
      onPointerCancel={() => (down.current = null)}
      onClick={() => revealFile(output)}
    >
      {ext}
    </button>
  );
}
