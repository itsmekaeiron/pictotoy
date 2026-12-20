import { AnimatePresence, MotionConfig, Reorder, motion, useDragControls, useReducedMotion, useSpring as useSpringValue } from "motion/react";
import * as ContextMenu from "@radix-ui/react-context-menu";
import * as Tooltip from "@radix-ui/react-tooltip";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  AlertTriangle,
  ArrowDownToLine,
  Ban,
  BookmarkPlus,
  CheckCircle2,
  ChevronDown,
  CircleAlert,
  ClipboardPaste,
  Clock,
  Columns2,
  Crop,
  FileImage,
  FolderOpen,
  FolderPlus,
  ImagePlus,
  Info,
  ListX,
  PanelLeftClose,
  PanelLeftOpen,
  Loader2,
  Palette,
  Pause,
  Redo2,
  Play,
  ScanFace,
  RotateCcw,
  SlidersHorizontal,
  Square,
  Trash2,
  Undo2,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import "./App.css";
import {
  inDesktopApp,
  ipc,
  toUiError,
  type ConvertSettings,
  type FormatEntry,
  type Inspection,
  type ResultStats,
  type Stage,
  type UpscaleModel,
  type UpscaleSettings,
  type ViewInfo,
  type Warning,
} from "./ipc";
import { AboutDialog } from "./AboutDialog";
import { Segmented, Toggle } from "./controls";
import { useInspectorTab, type InspectorTab } from "./inspector";
import { LookPanel, lookLabel } from "./LookStudio";
import { FaceOverlay, RetouchPanel, retouchLabel } from "./Retouch";
import { CropOverlay, FramePanel, commitCrop, cropLock, frameFaces, useCropSmallFix, viewFraming } from "./FramePanel";
import { NO_FRAME, fills, isIdentity, wantsFaces } from "./frame";
import { CommandPalette, copyText, filePath, isRetryable, revealFile } from "./CommandPalette";
import { WOBBLE_FROM, springs, useSpring } from "./motion";
import { PerfOverlay } from "./PerfOverlay";
import { BUILT_IN_PRESETS, matchPreset } from "./presets";
import { entryTitle } from "./history";
import { chosenSubjects, editsInView, hasOwn, hasPhotoEdits, settingsFor, isActive, isPending, isRunnable, pageOf, runKey, useWorkspaceStore, type QueueItem } from "./store";
import { Hint, Titlebar, TotoyMark, detectPlatform } from "./Titlebar";
import { PasteDialog } from "./PasteDialog";
import { DragOutChip, draggingOut } from "./DragOut";
import { SampleButton, SampleTip } from "./Sample";
import { VersionsSection } from "./VersionsPanel";
import { WatchSection } from "./WatchPanel";
import { listenOutside } from "./watching";
import { isTyping } from "./keys";
import { ShortcutsDialog, useShortcuts } from "./ShortcutsDialog";
import { GoalCards, GoalSection, showMoreOptions, useGoal } from "./GoalPanel";
import { useLayout } from "./layout";
import { INSPECTOR_WIDTH } from "./choices";
import type { CSSProperties } from "react";
import { QUEUE_WINDOW_MIN, queueWindow, revealTop } from "./queueWindow";
import { isSelected, selectionCount, selectionOf } from "./selection";
import { viewerControls } from "./viewer/controls";
import type { GpuGrade, GpuLut } from "./viewer/gpuLook";
import { cachedLut, checkGpu, gpuUsable, loadLut, lutKey, useGpuCheck } from "./viewer/lutCache";
import { displaySpace } from "./viewer/tiles";
import { Viewer } from "./viewer/Viewer";

const PLATFORM = detectPlatform();
const MOD = PLATFORM === "macos" ? "⌘" : "Ctrl+";

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function readableExtensions(formats: FormatEntry[]) {
  return formats.filter((f) => f.read).flatMap((f) => f.extensions);
}

async function pickFiles(formats: FormatEntry[]) {
  const picked = await open({
    multiple: true,
    filters: [{ name: "Images", extensions: readableExtensions(formats) }],
  });
  return picked ? (Array.isArray(picked) ? picked : [picked]) : [];
}

async function pickFolder() {
  const picked = await open({ directory: true, multiple: false });
  return typeof picked === "string" ? [picked] : [];
}

/** True when a key press belongs to a text field, menu or dialog rather than to the app. */

async function chooseOutputFolder() {
  const dir = await open({ directory: true, multiple: false });
  if (typeof dir === "string") useWorkspaceStore.getState().updateOutput({ dir });
}

function App() {
  const formats = useWorkspaceStore((s) => s.formats);
  const init = useWorkspaceStore((s) => s.init);
  const addPaths = useWorkspaceStore((s) => s.addPaths);
  const [isDragOver, setIsDragOver] = useState(false);
  const queueCollapsed = useLayout((s) => s.queueCollapsed);
  const inspectorWidth = useLayout((s) => s.inspectorWidth);

  useEffect(() => (inDesktopApp ? init() : undefined), [init]);
  // Files opened from Explorer, and photos arriving in a watched folder.
  useEffect(() => (inDesktopApp ? listenOutside() : undefined), []);

  // Native drag-and-drop: the webview hands us real file paths (folders included).
  useEffect(() => {
    if (!inDesktopApp) return;
    const unlisten = getCurrentWebview().onDragDropEvent((event) => {
      // Our own files on their way out aren't being added.
      if (draggingOut()) return;
      const { type } = event.payload;
      if (type === "enter" || type === "over") setIsDragOver(true);
      else if (type === "leave") setIsDragOver(false);
      else if (type === "drop") {
        setIsDragOver(false);
        void addPaths(event.payload.paths);
      }
    });
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [addPaths]);

  const browseFiles = async () => {
    const paths = await pickFiles(formats);
    if (paths.length) await addPaths(paths);
  };
  const browseFolder = async () => {
    const paths = await pickFolder();
    if (paths.length) await addPaths(paths);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const store = useWorkspaceStore.getState();
      const mod = event.metaKey || event.ctrlKey;
      const key = event.key.toLowerCase();
      // The webview's own browser keys: reloading would drop the queue; print and find do nothing useful here.
      if (import.meta.env.PROD && (key === "f5" || (mod && ["r", "p", "f", "g"].includes(key)))) {
        event.preventDefault();
        return;
      }
      if (mod && key === "k") {
        event.preventDefault();
        store.setPaletteOpen(!store.paletteOpen);
        return;
      }
      if (mod && key === "o") {
        event.preventDefault();
        store.setPaletteOpen(false);
        void (event.shiftKey ? browseFolder() : browseFiles());
        return;
      }
      if (isTyping(event)) return;
      if (event.key === "?" && !mod && !event.altKey) {
        event.preventDefault();
        useShortcuts.getState().setOpen(true);
        return;
      }
      if (mod && key === "b" && !event.shiftKey) {
        event.preventDefault();
        const layout = useLayout.getState();
        layout.set({ queueCollapsed: !layout.queueCollapsed });
        return;
      }
      const many = selectionCount(store) > 1;
      if (mod && key === "a" && !event.shiftKey) {
        event.preventDefault();
        store.selectAll();
      } else if (mod && event.shiftKey && key === "c") {
        event.preventDefault();
        store.copyEdits();
      } else if (mod && event.shiftKey && key === "v") {
        event.preventDefault();
        if (store.copied) store.setPasteOpen(true);
        else store.notify(`Nothing to paste yet: select a photo and press ${MOD}Shift+C to copy its edits.`);
      } else if (mod && key === "v" && !event.shiftKey) {
        event.preventDefault();
        void store.paste();
      } else if (mod && key === "z" && !event.shiftKey) {
        event.preventDefault();
        store.undo();
      } else if (mod && ((key === "z" && event.shiftKey) || key === "y")) {
        event.preventDefault();
        store.redo();
      } else if ((event.key === "Delete" || event.key === "Backspace") && store.selectedId) {
        event.preventDefault();
        if (many) store.removeItems(selectionOf(store).map((i) => i.id));
        else store.removeItem(store.selectedId);
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        const delta = event.key === "ArrowUp" ? -1 : 1;
        if (event.altKey) store.moveSelected(delta);
        else if (event.shiftKey) {
          // Grow or shrink the selection from where it started.
          const at = store.items.findIndex((i) => i.id === store.selectedId);
          const next = store.items[at + delta];
          if (next) store.selectRange(next.id);
        } else store.selectAdjacent(delta);
      } else if (key === "c" && !mod && !event.altKey && !event.shiftKey && store.selectedId) {
        event.preventDefault();
        useInspectorTab.getState().setTab("frame");
      } else if (event.key === "Escape" && many) {
        store.clearSelection();
      } else if (event.key === "Escape" && store.batchIds.length > 0) {
        store.cancelAll();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <MotionConfig reducedMotion="user">
    <Tooltip.Provider delayDuration={400}>
      <main className="app-shell">
        <Titlebar platform={PLATFORM} />
        {inDesktopApp ? (
          <section
            className={`workspace${queueCollapsed ? " is-queue-collapsed" : ""}`}
            aria-label="Photo workspace"
            style={{ "--width-inspector": `${inspectorWidth}px` } as CSSProperties}
          >
            <Queue onBrowseFiles={browseFiles} onBrowseFolder={browseFolder} />
            <Canvas isDragOver={isDragOver} onBrowseFiles={browseFiles} />
            <Inspector />
            <CommandPalette
              browseFiles={() => void browseFiles()}
              browseFolder={() => void browseFolder()}
              chooseOutputFolder={() => void chooseOutputFolder()}
              mod={MOD}
            />
            <AboutDialog />
            <PasteDialog />
            <ShortcutsDialog mod={MOD} />
            <Toast />
            <PerfOverlay />
          </section>
        ) : (
          <div className="browser-notice">
            <Info size={16} aria-hidden="true" />
            Pictotoy reads and writes files through the desktop app. Run <code>npm run tauri dev</code>.
          </div>
        )}
      </main>
    </Tooltip.Provider>
    </MotionConfig>
  );
}

/** The last session, offered back: its photos with their crops, looks and retouching. */
function RestorePrompt() {
  const restore = useWorkspaceStore((s) => s.restore);
  if (!restore) return null;
  const n = restore.items.length;
  const edited = restore.items.some((i) => i.own || i.people) || !!(restore.edits.look || restore.edits.retouch || restore.edits.frame);
  const when = restore.savedAt ? new Date(restore.savedAt).toLocaleString(undefined, { weekday: "long", hour: "numeric", minute: "2-digit" }) : null;
  return (
    <section className="restore-prompt" aria-labelledby="restore-title" role="region">
      <div>
        <h3 id="restore-title">Pick up where you left off?</h3>
        <p>
          {n} {n === 1 ? "photo" : "photos"}
          {when ? ` from ${when}` : ""}
          {edited ? ", with their crops, looks and retouching." : "."}
        </p>
      </div>
      <div className="restore-actions">
        <button className="convert-button" type="button" onClick={() => void useWorkspaceStore.getState().restoreSession()} autoFocus>
          Restore
        </button>
        <button className="subtle-button" type="button" onClick={() => useWorkspaceStore.getState().startFresh()}>
          Start fresh
        </button>
      </div>
    </section>
  );
}

/** Short status messages (paste results, copy confirmations), announced to screen readers. */
function Toast() {
  const notice = useWorkspaceStore((s) => s.notice);
  const snappy = useSpring("snappy");
  return (
    <div className="toast-region" role="status" aria-live="polite">
      <AnimatePresence>
        {notice && (
          <motion.div
            key={notice.id}
            className="toast"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 8 }}
            transition={snappy}
          >
            <span>{notice.message}</span>
            {notice.action && (
              <button
                type="button"
                className="toast-action"
                onClick={() => {
                  notice.action!.run();
                  useWorkspaceStore.setState({ notice: null });
                }}
              >
                {notice.action.label}
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function MenuItem({ onSelect, children, shortcut, disabled }: { onSelect: () => void; children: React.ReactNode; shortcut?: string; disabled?: boolean }) {
  return (
    <ContextMenu.Item className="menu-item" onSelect={onSelect} disabled={disabled}>
      <span>{children}</span>
      {shortcut && <kbd className="menu-shortcut">{shortcut}</kbd>}
    </ContextMenu.Item>
  );
}

/** A thin bar whose fill follows `value` (0–1) on a spring, so stage jumps glide instead of snapping. */
function ProgressBar({ value, label, muted }: { value: number; label: string; muted?: boolean }) {
  const reduced = useReducedMotion();
  const { stiffness, damping } = springs.smooth;
  const scaleX = useSpringValue(value, { stiffness, damping });
  useEffect(() => {
    if (reduced) scaleX.jump(value);
    else scaleX.set(value);
  }, [value, reduced, scaleX]);
  return (
    <div
      className={`progress-track${muted ? " is-muted" : ""}`}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value * 100)}
    >
      <motion.div className="progress-fill" style={{ scaleX, originX: 0 }} />
    </div>
  );
}

const STAGE_LABEL: Record<Stage, string> = {
  retouching: "Retouching skin",
  reading: "Reading",
  decoding: "Decoding",
  grading: "Applying look",
  upscaling: "Upscaling",
  encoding: "Encoding",
  verifying: "Verifying",
  writing: "Saving",
};

function StatusIcon({ item }: { item: QueueItem }) {
  const blocked = item.warnings.some((w) => w.severity === "block");
  switch (item.status) {
    case "inspecting":
      return <Loader2 size={14} className="spin status-busy" aria-label="Reading" />;
    case "queued":
      return <Clock size={14} className="status-muted" aria-label="Waiting" />;
    case "converting":
      return item.paused ? (
        <Pause size={14} className="status-muted" aria-label="Paused" />
      ) : (
        <Loader2 size={14} className="spin status-busy" aria-label="Converting" />
      );
    case "done":
      return <CheckCircle2 size={14} className="status-ok" aria-label="Converted" />;
    case "failed":
    case "unreadable":
      return <CircleAlert size={14} className="status-error" aria-label="Failed" />;
    case "skipped":
    case "cancelled":
      return <Ban size={14} className="status-muted" aria-label={item.status === "skipped" ? "Skipped" : "Cancelled"} />;
    default:
      if (blocked) return <Ban size={14} className="status-error" aria-label="Can't convert with these settings" />;
      if (item.warnings.some((w) => w.severity === "warn"))
        return <AlertTriangle size={14} className="status-warn" aria-label="Has warnings" />;
      return null;
  }
}

/** "Upscaling" also covers shrinking to a size limit; name it for what this run does. */
function stageLabel(item: QueueItem) {
  if (item.stage === "upscaling" && item.convertedWith && !JSON.parse(item.convertedWith).upscale) return "Resizing";
  return STAGE_LABEL[item.stage ?? "reading"];
}

/** What a photo has of its own (look, retouch, frame), for its queue row. */
function ownLabel(item: QueueItem) {
  const parts: string[] = [];
  if (hasOwn(item, "look")) parts.push(item.own!.look ? lookLabel(item.own!.look) : "No look");
  if (hasOwn(item, "retouch")) parts.push(item.own!.retouch ? "Retouch" : "No retouch");
  if (hasOwn(item, "frame")) parts.push(item.own!.frame ? "Framed" : "Uncropped");
  return parts.join(", ");
}

function metaLine(item: QueueItem, paused: boolean) {
  const page = pageOf(item.path);
  const size = item.inspection
    ? `${page ? `Page ${page} · ` : ""}${item.inspection.info.width} × ${item.inspection.info.height} · ${formatBytes(item.inspection.fileSize)}`
    : "";
  switch (item.status) {
    case "inspecting":
      return "Reading…";
    case "unreadable":
      return item.error?.message ?? "Can't be read";
    case "queued":
      return paused ? "Paused" : "Waiting";
    case "converting":
      return item.paused ? "Paused" : `${stageLabel(item)}…`;
    case "done": {
      if (!item.report) return "Saved";
      const more = (item.report.variants ?? []).filter((v) => v.output).length;
      const versions = more ? `${more} more version${more === 1 ? "" : "s"}` : "";
      if (!item.report.output) return `Saved ${versions}`;
      return `Saved · ${formatBytes(item.report.bytesOut)}${versions ? ` + ${versions}` : ""}`;
    }
    case "skipped":
      return "Skipped: a file with that name exists";
    case "failed":
      return item.error?.message ?? "Failed";
    case "cancelled":
      return "Cancelled";
    default:
      return size;
  }
}

// Memoized: with hundreds of files, a change to one row (inspected, converting) re-renders only it.
/** With several photos selected: how many, and what can be done to all of them. */
function SelectionBar() {
  const count = useWorkspaceStore(selectionCount);
  const canPaste = useWorkspaceStore((s) => !!s.copied);
  const s = useWorkspaceStore.getState;
  if (count < 2) return null;
  return (
    <div className="selection-bar" role="toolbar" aria-label={`${count} photos selected`}>
      <span className="selection-count" aria-live="polite">
        {count} selected
      </span>
      <Hint label={`Convert these ${count} photos`}>
        <button className="icon-button" type="button" aria-label={`Convert these ${count} photos`} onClick={() => void s().retry(selectedIdsNow())}>
          <ArrowDownToLine size={15} aria-hidden="true" />
        </button>
      </Hint>
      <Hint label={canPaste ? `Paste edits on these ${count} photos (${MOD}Shift+V)` : `Copy a photo's edits first (${MOD}Shift+C)`}>
        <button className="icon-button" type="button" aria-label={`Paste edits on these ${count} photos`} disabled={!canPaste} onClick={() => s().setPasteOpen(true)}>
          <ClipboardPaste size={15} aria-hidden="true" />
        </button>
      </Hint>
      <Hint label={`Reset these ${count} photos`}>
        <button className="icon-button" type="button" aria-label={`Reset these ${count} photos`} onClick={() => s().resetPhotos(selectedIdsNow())}>
          <RotateCcw size={15} aria-hidden="true" />
        </button>
      </Hint>
      <Hint label={`Remove these ${count} photos (Delete)`}>
        <button className="icon-button" type="button" aria-label={`Remove these ${count} photos`} onClick={() => s().removeItems(selectedIdsNow())}>
          <Trash2 size={15} aria-hidden="true" />
        </button>
      </Hint>
      <Hint label="Select one photo again (Esc)">
        <button className="icon-button" type="button" aria-label="Clear the selection" onClick={() => s().clearSelection()}>
          <X size={15} aria-hidden="true" />
        </button>
      </Hint>
    </div>
  );
}

/** The selected photos' ids, in queue order, as they are now. */
const selectedIdsNow = () => selectionOf(useWorkspaceStore.getState()).map((i) => i.id);

// `still`: rows of a windowed queue mount and unmount as it scrolls, so they don't fly in or out.
const QueueRow = memo(function QueueRow({ item, index, onDragStart, still = false }: { item: QueueItem; index: number; onDragStart: () => void; still?: boolean }) {
  const selected = useWorkspaceStore((s) => s.selectedId === item.id);
  // In a selection of several (shown or not); `many` is the selection's size when this row is in it.
  const inSelection = useWorkspaceStore((s) => isSelected(s, item.id));
  const many = useWorkspaceStore((s) => (isSelected(s, item.id) ? selectionCount(s) : 1));
  const hasCopied = useWorkspaceStore((s) => !!s.copied && s.copied.fromId !== item.id);
  const paused = useWorkspaceStore((s) => s.paused);
  const removeItem = useWorkspaceStore((s) => s.removeItem);
  const selectItem = useWorkspaceStore((s) => s.selectItem);
  const retry = useWorkspaceStore((s) => s.retry);
  const setCompare = useWorkspaceStore((s) => s.setCompare);
  const moveSelected = useWorkspaceStore((s) => s.moveSelected);
  const reduced = useReducedMotion();
  const snappy = useSpring("snappy");
  const smooth = useSpring("smooth");
  // Started from React's pointerdown, so a control that stops it (the drag-out chip) keeps the
  // row still: the default listener is native and would lift the row under a drag out of the window.
  const controls = useDragControls();
  const active = isActive(item);
  const canRetry = isRetryable(item);
  const blocked = item.warnings.some((w) => w.severity === "block");
  const convertLabel = canRetry ? "Retry" : item.status === "done" || item.status === "skipped" ? "Convert again" : "Convert this image";

  return (
    <Reorder.Item
      value={item}
      id={item.id}
      onDragStart={onDragStart}
      dragListener={false}
      dragControls={controls}
      onPointerDown={(e) => controls.start(e)}
      // New files fly in from the canvas side; a small per-row delay lets a drop read as a stream.
      initial={still ? false : reduced ? { opacity: 0 } : { opacity: 0, x: 48, scale: 0.97 }}
      animate={{ opacity: 1, x: 0, scale: 1, transition: { ...smooth, delay: reduced ? 0 : Math.min(index, 12) * 0.02 } }}
      exit={still ? undefined : reduced ? { opacity: 0 } : { opacity: 0, scale: 0.97, height: 0, transition: snappy }}
      whileDrag={reduced ? undefined : { scale: 1.02 }}
      transition={snappy}
      className={`queue-item${selected ? " is-selected" : inSelection ? " is-also-selected" : ""}${item.status === "failed" || item.status === "unreadable" ? " is-failed" : ""}`}
    >
      <ContextMenu.Root>
      {/* A right-click inside the selection keeps it, so its menu acts on all of them. */}
      <ContextMenu.Trigger asChild onContextMenu={() => !inSelection && selectItem(item.id)}>
      <button
        type="button"
        className="queue-item-main"
        onClick={(e) => {
          const s = useWorkspaceStore.getState();
          if (e.shiftKey) s.selectRange(item.id);
          else if (e.ctrlKey || e.metaKey) s.toggleSelect(item.id);
          else selectItem(item.id);
        }}
        aria-pressed={inSelection}
        aria-current={selected || undefined}
        aria-keyshortcuts="Shift+F10"
        title={item.path}
      >
        {item.thumbUrl ? (
          <img className="queue-thumbnail" src={item.thumbUrl} alt="" draggable={false} />
        ) : (
          <span className="queue-thumbnail" aria-hidden="true" />
        )}
        <span className="queue-file-copy">
          <span className="queue-file-name">
            <span className="truncate">{item.name}</span>
            {ownLabel(item) && (
              <span className="queue-own" title={`Its own: ${ownLabel(item)}. Other photos use the defaults.`}>
                <Palette size={12} aria-label={`Has its own ${ownLabel(item)}`} />
              </span>
            )}
          </span>
          <span className="queue-file-meta" title={item.error?.detail}>
            {metaLine(item, paused)}
          </span>
        </span>
        <span className="queue-status">
          <StatusIcon item={item} />
        </span>
      </button>
      </ContextMenu.Trigger>
        <ContextMenu.Portal>
          <ContextMenu.Content className="menu" aria-label={many > 1 ? `Actions for ${many} photos` : `Actions for ${item.name}`}>
            {many > 1 ? (
              <MenuItem onSelect={() => void retry(selectedIdsNow())}>Convert {many} photos</MenuItem>
            ) : (
              <MenuItem onSelect={() => void retry([item.id])} disabled={!isRunnable(item) || blocked}>
                {convertLabel}
              </MenuItem>
            )}
            <MenuItem onSelect={() => setCompare(true)} shortcut="Space" disabled={!item.inspection}>
              Compare with the result
            </MenuItem>
            <ContextMenu.Separator className="menu-separator" />
            <MenuItem onSelect={() => revealFile(item.path)}>Show original in folder</MenuItem>
            {item.report?.output && <MenuItem onSelect={() => revealFile(item.report!.output!)}>Show converted file in folder</MenuItem>}
            <MenuItem onSelect={() => copyText(filePath(item.path), "Path")}>Copy path</MenuItem>
            <ContextMenu.Separator className="menu-separator" />
            <MenuItem onSelect={() => moveSelected(-1)} shortcut="Alt+↑" disabled={index === 0}>
              Move up
            </MenuItem>
            <MenuItem onSelect={() => moveSelected(1)} shortcut="Alt+↓" disabled={index === useWorkspaceStore.getState().items.length - 1}>
              Move down
            </MenuItem>
            <ContextMenu.Separator className="menu-separator" />
            <MenuItem onSelect={() => useWorkspaceStore.getState().copyEdits(item.id)} shortcut={`${MOD}Shift+C`} disabled={many > 1}>
              Copy edits
            </MenuItem>
            <MenuItem onSelect={() => useWorkspaceStore.getState().setPasteOpen(true)} shortcut={`${MOD}Shift+V`} disabled={!hasCopied}>
              {many > 1 ? `Paste edits on ${many} photos…` : "Paste edits…"}
            </MenuItem>
            <ContextMenu.Separator className="menu-separator" />
            {many > 1 ? (
              <>
                <MenuItem onSelect={() => useWorkspaceStore.getState().resetPhotos(selectedIdsNow())}>Reset {many} photos</MenuItem>
                <MenuItem onSelect={() => useWorkspaceStore.getState().removeItems(selectedIdsNow())} shortcut="Delete">
                  Remove {many} photos
                </MenuItem>
              </>
            ) : (
              <>
                <MenuItem onSelect={() => useWorkspaceStore.getState().resetPhoto(item.id)} disabled={!hasPhotoEdits(item)}>
                  Reset this photo
                </MenuItem>
                <MenuItem onSelect={() => removeItem(item.id)} shortcut="Delete">
                  {active ? "Cancel and remove" : "Remove from queue"}
                </MenuItem>
              </>
            )}
          </ContextMenu.Content>
        </ContextMenu.Portal>
      </ContextMenu.Root>
      <div className="queue-actions">
        <DragOutChip item={item} />
        {canRetry && (
          <button
            className="icon-button"
            type="button"
            onClick={() => void retry([item.id])}
            aria-label={`Retry ${item.name}`}
            title="Retry"
          >
            <RotateCcw size={14} aria-hidden="true" />
          </button>
        )}
        <button
          className="icon-button queue-remove"
          type="button"
          onClick={() => removeItem(item.id)}
          aria-label={`${active ? "Cancel and remove" : "Remove"} ${item.name}`}
          title={active ? "Cancel and remove" : "Remove from queue"}
        >
          <X size={14} aria-hidden="true" />
        </button>
      </div>
      {active && <ProgressBar value={item.progress ?? 0} label={`${item.name} progress`} muted={paused || item.paused} />}
    </Reorder.Item>
  );
});

function Queue({ onBrowseFiles, onBrowseFolder }: { onBrowseFiles: () => void; onBrowseFolder: () => void }) {
  const items = useWorkspaceStore((s) => s.items);
  const reorder = useWorkspaceStore((s) => s.reorder);
  const beginReorder = useWorkspaceStore((s) => s.beginReorder);
  const clearQueue = useWorkspaceStore((s) => s.clearQueue);
  const selectedId = useWorkspaceStore((s) => s.selectedId);
  const collapsed = useLayout((s) => s.queueCollapsed);
  const setLayout = useLayout((s) => s.set);
  const { scrollRef, range, padTop, padBottom, reveal } = useQueueWindow(items.length);
  const shown = range ? items.slice(range[0], range[1]) : items;
  const offset = range ? range[0] : 0;
  // A photo selected off screen (undo, the command palette) scrolls into view.
  useEffect(() => {
    const at = items.findIndex((i) => i.id === selectedId);
    if (at >= 0) reveal(at);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedId]);

  if (collapsed)
    return (
      <nav className="queue-panel queue-rail" aria-label="Photos (list hidden)">
        <Hint label={`Show the photo list (${MOD}B)`}>
          <button className="icon-button" type="button" aria-label="Show the photo list" aria-expanded={false} onClick={() => setLayout({ queueCollapsed: false })}>
            <PanelLeftOpen size={16} aria-hidden="true" />
          </button>
        </Hint>
        {items.length > 0 && (
          <span className="count-badge" aria-label={`${items.length} ${items.length === 1 ? "photo" : "photos"}`}>
            {items.length}
          </span>
        )}
        <Hint label={`Add photos (${MOD}O)`}>
          <button className="rail-button" type="button" onClick={onBrowseFiles} aria-label="Add photos">
            <ImagePlus size={16} aria-hidden="true" />
          </button>
        </Hint>
        <Hint label={`Add folder (${MOD}Shift+O)`}>
          <button className="rail-button" type="button" onClick={onBrowseFolder} aria-label="Add folder">
            <FolderPlus size={16} aria-hidden="true" />
          </button>
        </Hint>
      </nav>
    );

  return (
    <aside className="queue-panel" aria-label="Photo list">
      <div className="panel-heading">
        <div>
          <p className="eyebrow">TO CONVERT</p>
          <h1>
            Photos <span className="count-badge">{items.length}</span>
          </h1>
        </div>
        <div className="heading-actions">
          <Hint label={`Hide the photo list (${MOD}B)`}>
            <button className="icon-button" type="button" onClick={() => setLayout({ queueCollapsed: true })} aria-label="Hide the photo list" aria-expanded>
              <PanelLeftClose size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Clear the list (${MOD}Z to undo)`}>
            <button
              className="icon-button"
              type="button"
              onClick={clearQueue}
              disabled={items.length === 0}
              aria-label="Clear the list"
            >
              <ListX size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Add folder (${MOD}Shift+O)`}>
            <button className="icon-button" type="button" onClick={onBrowseFolder} aria-label="Add folder">
              <FolderPlus size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Add photos (${MOD}O)`}>
            <button className="icon-button" type="button" onClick={onBrowseFiles} aria-label="Add photos">
              <ImagePlus size={16} aria-hidden="true" />
            </button>
          </Hint>
        </div>
      </div>

      <SelectionBar />

      <motion.div className="queue-content" layoutScroll ref={scrollRef}>
        {items.length === 0 ? (
          <div className="queue-empty">
            <div className="empty-icon">
              <FileImage size={18} aria-hidden="true" />
            </div>
            <p className="empty-title">No photos yet</p>
            <p className="empty-copy">Add photos or a whole folder. Folders inside it are included.</p>
            <button className="text-button" type="button" onClick={onBrowseFiles}>
              <FolderOpen size={15} aria-hidden="true" />
              Choose photos
            </button>
            <button className="text-button" type="button" onClick={() => void useWorkspaceStore.getState().paste()}>
              <ClipboardPaste size={15} aria-hidden="true" />
              Paste ({MOD}V)
            </button>
          </div>
        ) : (
          <Reorder.Group
            axis="y"
            values={items}
            onReorder={reorder}
            className="queue-list"
            style={range ? { paddingTop: padTop, paddingBottom: padBottom } : undefined}
            aria-label="Photos to convert. Drag or press Alt+Arrow keys to reorder."
          >
            {range ? (
              shown.map((item, index) => <QueueRow key={item.id} item={item} index={offset + index} onDragStart={beginReorder} still />)
            ) : (
              <AnimatePresence initial={false}>
                {shown.map((item, index) => (
                  <QueueRow key={item.id} item={item} index={offset + index} onDragStart={beginReorder} />
                ))}
              </AnimatePresence>
            )}
          </Reorder.Group>
        )}
      </motion.div>

      <div className="queue-footer">
        <button className="subtle-button" type="button" onClick={onBrowseFiles}>
          <ImagePlus size={15} aria-hidden="true" />
          Add photos
        </button>
        <span className="queue-footnote">or drop them anywhere</span>
      </div>
    </aside>
  );
}

type Loadable<T> = { value?: T; loading: boolean; error?: string };
const idle = { loading: false };

type AfterView = { view: ViewInfo; stats: ResultStats | null; saved: boolean };

function resultLabel(after: AfterView | undefined, item: QueueItem, formatName: string, settings: ConvertSettings) {
  if (!after) return "Result";
  if (after.saved) return `Saved file · ${formatBytes(item.report?.bytesOut ?? 0)}`;
  const mode = settings.lossless ? "lossless" : `quality ${settings.quality}`;
  const s = after.stats;
  if (!s) return `${formatName} ${mode}`;
  const fidelity = s.identical ? "identical pixels" : s.psnr !== null ? `${s.psnr.toFixed(1)} dB` : "";
  const size = s.bytes !== null ? `about ${formatBytes(s.bytes)}` : null;
  // A look and upscaling change pixels by design; fidelity compares against the adjusted image.
  const look = settings.look && settings.look.strength > 0 ? `${lookLabel(settings.look)} look` : null;
  const retouched = settings.retouch && (chosenSubjects(item)?.length ?? 1) > 0 ? "Skin retouched" : null;
  const upscaled = settings.upscale ? `Upscaled ${settings.upscale.factor}×` : null;
  const framed = !isIdentity(settings.frame) && !item.warnings.some((w) => w.kind === "frameAnimation") ? "Framed" : null;
  const resized = framed || (settings.maxEdge !== null && after.view.width !== (item.inspection?.info.width ?? 0) * (settings.upscale?.factor ?? 1)) ? `${after.view.width} × ${after.view.height}` : null;
  const changed = look || retouched || upscaled || resized;
  const vs = changed && fidelity ? `${fidelity} vs. ${upscaled ? "upscaled" : framed ? "framed" : resized ? "resized" : "edited"}` : fidelity;
  return [retouched, framed, look, upscaled, resized, `${formatName} ${mode}`, size, vs].filter(Boolean).join(" · ");
}

/** Undo and redo, each naming what it would change. */
function HistoryButtons() {
  const last = useWorkspaceStore((s) => s.past[s.past.length - 1]);
  const next = useWorkspaceStore((s) => s.future[s.future.length - 1]);
  const undo = useWorkspaceStore((s) => s.undo);
  const redo = useWorkspaceStore((s) => s.redo);
  const undoLabel = last ? `Undo ${entryTitle(last)} (${MOD}Z)` : "Nothing to undo";
  const redoLabel = next ? `Redo ${entryTitle(next)} (${MOD}Shift+Z)` : "Nothing to redo";
  return (
    <>
      <Hint label={undoLabel}>
        <button type="button" className="tool-button" aria-label={undoLabel} disabled={!last} onClick={undo}>
          <Undo2 size={16} aria-hidden="true" />
        </button>
      </Hint>
      <Hint label={redoLabel}>
        <button type="button" className="tool-button" aria-label={redoLabel} disabled={!next} onClick={redo}>
          <Redo2 size={16} aria-hidden="true" />
        </button>
      </Hint>
    </>
  );
}

/**
 * The rows of a long queue that are on screen. Rows are all one height, so the window is
 * worked out from the scroll position; the rest is padding. Reorder keeps rows that aren't
 * rendered in their places, and dragging works within what's shown.
 */
function useQueueWindow(count: number) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, height: 800 });
  const pitch = useRef(0);
  const windowed = count > QUEUE_WINDOW_MIN;
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !windowed) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      // One row's height plus the gap between rows.
      const row = el.querySelector<HTMLElement>(".queue-item");
      if (row) pitch.current = row.offsetHeight + (parseFloat(getComputedStyle(row.parentElement!).rowGap) || 0);
      setView({ top: el.scrollTop, height: el.clientHeight });
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    update();
    el.addEventListener("scroll", onScroll, { passive: true });
    const observer = new ResizeObserver(onScroll);
    observer.observe(el);
    return () => {
      el.removeEventListener("scroll", onScroll);
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [windowed]);
  const p = pitch.current || 61;
  const w = queueWindow(count, view.top, view.height, p);
  const reveal = (index: number) => {
    const el = scrollRef.current;
    if (el && w) el.scrollTop = revealTop(index, el.scrollTop, el.clientHeight, p);
  };
  return {
    scrollRef,
    range: w ? ([w.start, w.end] as const) : null,
    padTop: w?.padTop ?? 0,
    padBottom: w?.padBottom ?? 0,
    reveal,
  };
}

/** Orders retouch previews: Rust gives up on older ones still running. */
let retouchTicket = 0;

/** How long a photo shows before its neighbors are decoded in the background. */
const PREFETCH_DELAY_MS = 250;
/** How long a look stays the same before its full table replaces the draft. */
const FULL_LUT_DELAY_MS = 150;

function Canvas({ isDragOver, onBrowseFiles }: { isDragOver: boolean; onBrowseFiles: () => void }) {
  const item = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  // This photo's settings: the defaults, with its own look and retouch if it has them.
  const settings = settingsFor(useWorkspaceStore((s) => s.settings), item);
  const formats = useWorkspaceStore((s) => s.formats);
  const reduced = useReducedMotion();
  const smooth = useSpring("smooth");
  const snappy = useSpring("snappy");
  const gentle = useSpring("gentle");
  const compare = useWorkspaceStore((s) => s.compare);
  const setCompare = useWorkspaceStore((s) => s.setCompare);
  const removeItem = useWorkspaceStore((s) => s.removeItem);
  const [zoom, setZoom] = useState({ percent: 100, fitted: true });
  const [reload, setReload] = useState(0);
  const [before, setBefore] = useState<Loadable<ViewInfo>>(idle);
  const [after, setAfter] = useState<Loadable<AfterView>>(idle);
  const controls = viewerControls;
  const path = item?.inspection ? item.path : null;
  const settingsKey = item ? runKey(settings, item) : JSON.stringify(settings);
  const saved =
    item?.status === "done" && item.report?.output && item.convertedWith === settingsKey ? item.report.output : null;
  const tab = useInspectorTab((s) => s.tab);
  const drawing = useInspectorTab((s) => s.drawing);
  const detectFaces = useWorkspaceStore((s) => s.detectFaces);
  // Skin retouching, live: the chosen people (faces are found first if they aren't known yet).
  const retouchable = !item?.warnings.some((w) => w.kind === "retouchHdr" || w.kind === "retouchAnimated");
  const retouch = settings.retouch && retouchable ? settings.retouch : null;
  const subjects = item ? chosenSubjects(item) : null;
  const retouchKey = retouch && subjects && subjects.length > 0 ? JSON.stringify([retouch, subjects]) : null;
  const [retouchedOf, setRetouched] = useState<{ base: number; view: ViewInfo } | null>(null);
  // Framing that follows faces needs them found too.
  const framingFaces = wantsFaces(settings.frame);
  useEffect(() => {
    if ((retouch || framingFaces) && item?.inspection && !item.people && !item.detecting) void detectFaces(item.id);
  }, [retouch, framingFaces, item?.id, item?.inspection, item?.people, item?.detecting, detectFaces]);
  const formatName = formats.find((f) => f.id === settings.format)?.name ?? settings.format.toUpperCase();
  // The look, shown live in the main view (HDR sources keep their colors, as in the conversion).
  const look = settings.look && settings.look.strength > 0 && !item?.warnings.some((w) => w.kind === "lookHdr") ? settings.look : null;
  const color = !(item?.inspection?.info.grayscale ?? false);
  const [graded, setGraded] = useState<ViewInfo | null>(null);
  const lookKey = look ? JSON.stringify(look) : null;
  const [retouchBusy, setRetouchBusy] = useState(false);

  useEffect(() => {
    if (!path) {
      setBefore(idle);
      return;
    }
    let cancelled = false;
    setBefore({ loading: true });
    ipc.openView(path, displaySpace).then(
      (value) => !cancelled && setBefore({ value, loading: false }),
      (error) => !cancelled && setBefore({ loading: false, error: toUiError(error).message }),
    );
    return () => {
      cancelled = true;
    };
  }, [path, reload]);

  // Once this photo shows, open its neighbors in the queue in the background, so stepping to
  // the next or previous one finds it decoded (Rust shares a decode already under way).
  const shownId = before.value?.id;
  useEffect(() => {
    if (shownId === undefined || !item) return;
    const timer = setTimeout(() => {
      const { items } = useWorkspaceStore.getState();
      const at = items.findIndex((i) => i.id === item.id);
      for (const neighbor of [items[at + 1], items[at - 1]]) {
        if (neighbor?.inspection && neighbor.status !== "failed") void ipc.openView(neighbor.path, displaySpace).catch(() => {});
      }
    }, PREFETCH_DELAY_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shownId]);

  // The look, live: on the GPU (below), or a view sharing the original's pixels, graded tile by
  // tile as it's drawn.
  const baseId = before.value?.id;
  // Retouching: first at a level where faces are small (quick, while sliders move), then at full
  // resolution once the settings rest.
  useEffect(() => {
    if (baseId === undefined || !retouchKey || !retouch || !subjects) {
      setRetouched(null);
      setRetouchBusy(false);
      return;
    }
    let cancelled = false;
    setRetouchBusy(true);
    const ticket = ++retouchTicket;
    const open = (full: boolean) =>
      ipc.openRetouchView(baseId, retouch, subjects, color, full, displaySpace, ticket).then(
        (view) => {
          if (cancelled) return;
          setRetouched({ base: baseId, view });
          if (full) setRetouchBusy(false);
        },
        () => !cancelled && setRetouchBusy(false),
      );
    const quick = setTimeout(() => void open(false), 40);
    const full = setTimeout(() => void open(true), 500);
    return () => {
      cancelled = true;
      clearTimeout(quick);
      clearTimeout(full);
    };
    // retouchKey stands in for retouch and subjects.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseId, retouchKey, color]);
  // Another photo's retouch is never shown, not even for a moment.
  const retouched = retouchKey && retouchedOf && retouchedOf.base === baseId ? retouchedOf.view : null;
  const lookBase = retouched?.id ?? baseId;
  // The look on the GPU: the viewer grades what it draws through the look's table, so the
  // strength slider is a uniform and another look is a table swap. HDR views, a GPU that failed
  // its check, and the comparison (whose stand-in is the edited view) grade on the CPU.
  const gpuCheck = useGpuCheck();
  const onGpu = !!look && gpuUsable(gpuCheck) && !before.value?.hdr;
  const wantedLut = onGpu && look ? lutKey(look, color) : null;
  const [lut, setLut] = useState<GpuLut | null>(null);
  const [lutFailed, setLutFailed] = useState<string | null>(null);
  useEffect(() => {
    if (!wantedLut || !look) return;
    const hit = cachedLut(wantedLut);
    if (hit) {
      setLut(hit);
      return;
    }
    let cancelled = false;
    let full = false;
    // The last table stays on screen until this one arrives; a stale one is dropped. A small
    // draft table comes first (a slider drag asks for a new table every step); the full one
    // follows once the look has stayed the same for a moment.
    loadLut(look, color, true).then(
      (draft) => {
        if (cancelled || full) return;
        setLut(draft);
        setLutFailed(null);
      },
      () => {},
    );
    const timer = setTimeout(() => {
      loadLut(look, color).then(
        (loaded) => {
          if (cancelled) return;
          full = true;
          setLut(loaded);
          setLutFailed(null);
          void checkGpu(look, color, loaded);
        },
        () => !cancelled && setLutFailed(wantedLut),
      );
    }, FULL_LUT_DELAY_MS);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // wantedLut stands in for look and color (strength isn't in the table).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedLut]);
  const gpuFailed = !!wantedLut && lutFailed === wantedLut;
  const gpuGrade: GpuGrade | null = onGpu && look && lut && !gpuFailed ? { lut, strength: look.strength / 100 } : null;
  // The CPU grades when the GPU can't, and for the comparison's stand-in. Not while the first
  // table bakes: its view would be graded twice for a frame once the table arrives.
  const cpuLook = !!look && (!onGpu || gpuFailed || compare);
  useEffect(() => {
    if (lookBase === undefined || !look || !cpuLook) {
      setGraded(null);
      return;
    }
    let cancelled = false;
    ipc.openLookView(lookBase, look, color, displaySpace).then(
      (view) => !cancelled && setGraded(view),
      () => !cancelled && setGraded(null),
    );
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [lookBase, lookKey, color, cpuLook]);
  const edited = look && graded && cpuLook ? graded : retouched;
  // Framing: while the Frame tab is open the whole photo shows with the crop on it (and no
  // comparison); otherwise both sides show the crop.
  const editingFrame = tab === "frame" && !!item?.inspection;
  const comparing = compare && !editingFrame;
  const animationKept = item?.warnings.some((w) => w.kind === "frameAnimation") ?? false;
  const frameShown = animationKept ? null : (settings.frame ?? null);
  const baseView = before.value;
  const viewK = baseView && item?.inspection ? baseView.width / item.inspection.info.width : 1;
  const faces = useMemo(() => frameFaces(item), [item]);
  const focus = item?.focus ?? null;
  const framing = useMemo(
    () => (baseView ? viewFraming(frameShown, baseView.width, baseView.height, viewK, faces, editingFrame && !animationKept, focus) : null),
    [baseView, frameShown, viewK, faces, editingFrame, animationKept, focus],
  );
  const shown = !comparing && edited ? edited : (before.value ?? null);

  // The right side: the saved file if it matches the current settings, otherwise the result of
  // encoding with them now (debounced, so dragging the quality slider doesn't queue encodes).
  useEffect(() => {
    if (!compare || !path) {
      setAfter(idle);
      return;
    }
    let cancelled = false;
    setAfter((a) => ({ value: a.value, loading: true }));
    const timer = setTimeout(
      () => {
        const request: Promise<AfterView> = saved
          ? ipc.openView(saved, displaySpace).then((view) => ({ view, stats: null, saved: true }))
          : ipc.openResultView(path, settings, displaySpace, settings.retouch && item ? chosenSubjects(item) : null).then((r) => ({ ...r, saved: false }));
        request.then(
          (value) => !cancelled && setAfter({ value, loading: false }),
          (error) => !cancelled && setAfter({ loading: false, error: toUiError(error).message }),
        );
      },
      saved ? 0 : 250,
    );
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // settingsKey stands in for settings.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [compare, path, saved, settingsKey, reload]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event)) return;
      const target = event.target as HTMLElement;
      const mod = event.metaKey || event.ctrlKey;
      if (event.key === " " && !mod) {
        // Space toggles compare, except on buttons that Space should press (a selected queue row is fine).
        if (target.tagName === "BUTTON" && !target.classList.contains("queue-item-main")) return;
        if (target.getAttribute("role") === "slider") return;
        event.preventDefault();
        setCompare((c) => !c);
      } else if (mod && event.key === "0") {
        event.preventDefault();
        controls.current?.fit();
      } else if (mod && event.key === "1") {
        event.preventDefault();
        controls.current?.actualSize();
      } else if (mod && (event.key === "=" || event.key === "+")) {
        event.preventDefault();
        controls.current?.zoomBy(2);
      } else if (mod && event.key === "-") {
        event.preventDefault();
        controls.current?.zoomBy(0.5);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [controls, setCompare]);

  const info = item?.inspection?.info;
  const hasView = !!before.value;
  const failed = item && (item.status === "unreadable" || before.error);
  const profile = item?.inspection?.metadata.icc
    ? "the embedded profile"
    : info?.cicp
      ? "the CICP color description"
      : null;
  const space = displaySpace === "displayP3" ? "Display P3" : "sRGB";

  return (
    <section className="preview-panel" aria-label="Image preview">
      <div className="preview-toolbar">
        <div className="preview-title-wrap">
          <span className="preview-title" title={item?.path}>
            {item?.name ?? "Preview"}
          </span>
          {info && (
            <span className="preview-subtitle">
              {info.format.toUpperCase()}
              {item && pageOf(item.path) ? ` · page ${pageOf(item.path)} of ${info.pages ?? "?"}` : ""} · {info.width} ×{" "}
              {info.height} ·{" "}
              {info.float ? "32-bit float" : `${info.bitDepth}-bit`}
              {info.frames > 1 ? ` · ${info.frames} frames` : ""}
            </span>
          )}
        </div>
        <div className="preview-tools">
          <HistoryButtons />
          <span className="toolbar-divider" aria-hidden="true" />
          <Hint label="Compare with the result (Space)">
            <button
              type="button"
              className={`tool-button${compare ? " is-active" : ""}`}
              aria-pressed={compare}
              aria-label="Compare with the result"
              disabled={!hasView}
              onClick={() => setCompare((c) => !c)}
            >
              <Columns2 size={16} aria-hidden="true" />
            </button>
          </Hint>
          <span className="toolbar-divider" aria-hidden="true" />
          <Hint label={`Zoom out (${MOD}−)`}>
            <button
              type="button"
              className="tool-button"
              aria-label="Zoom out"
              disabled={!hasView}
              onClick={() => controls.current?.zoomBy(0.5)}
            >
              <ZoomOut size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Fit (${MOD}0) or actual pixels (${MOD}1)`}>
            <button
              type="button"
              className="zoom-label"
              aria-label={`Zoom ${zoom.percent}%. Toggle fit and actual pixels`}
              disabled={!hasView}
              onClick={() => controls.current?.toggleFitActual()}
            >
              {zoom.percent}%
            </button>
          </Hint>
          <Hint label={`Zoom in (${MOD}+)`}>
            <button
              type="button"
              className="tool-button"
              aria-label="Zoom in"
              disabled={!hasView}
              onClick={() => controls.current?.zoomBy(2)}
            >
              <ZoomIn size={16} aria-hidden="true" />
            </button>
          </Hint>
        </div>
      </div>

      <ContextMenu.Root>
      <ContextMenu.Trigger asChild disabled={!item}>
      <motion.div
        className="preview-canvas"
        animate={isDragOver && !reduced ? { scale: 1.008 } : { scale: 1 }}
        transition={smooth}
      >
        {failed ? (
          <div className="canvas-empty">
            <div className="canvas-empty-mark">
              <CircleAlert size={24} aria-hidden="true" />
            </div>
            <h2>This image can't be opened</h2>
            <p>{item.error?.message ?? before.error}</p>
            <div className="empty-actions">
              {before.error && item.status !== "unreadable" && (
                <button className="text-button" type="button" onClick={() => setReload((r) => r + 1)}>
                  <RotateCcw size={15} aria-hidden="true" />
                  Try again
                </button>
              )}
              <button className="text-button" type="button" onClick={() => removeItem(item.id)}>
                <X size={15} aria-hidden="true" />
                Remove from queue
              </button>
            </div>
          </div>
        ) : item ? (
          <Viewer
            before={shown}
            after={comparing ? (after.loading && edited ? edited : (after.value?.view ?? null)) : null}
            afterIsResult={!(after.loading && edited)}
            frame={framing?.view ?? null}
            grade={gpuGrade && !cpuLook ? gpuGrade : null}
            compare={comparing}
            fitKey={item.id}
            controls={controls}
            onZoom={(percent, fitted) => setZoom({ percent, fitted })}
            onExpired={() => setReload((r) => r + 1)}
            compareLabel={`Original on the left, ${resultLabel(after.value, item, formatName, settings)} on the right`}
            overlay={
              editingFrame && hasView && framing && !animationKept && !fills(frameShown)
                ? (geo) => (
                    <CropOverlay
                      geo={geo}
                      placement={framing.placement}
                      lock={cropLock(settings.frame ?? NO_FRAME, framing.placement)}
                      onCommit={(rect) => {
                        // The crop was dragged in view pixels; store it as fractions.
                        commitCrop(item, settings.frame ?? NO_FRAME, framing.placement, rect, cropLock(settings.frame ?? NO_FRAME, framing.placement));
                      }}
                    />
                  )
                : !comparing && hasView && (tab === "retouch" || drawing) && item.people && info && framing
                  ? (geo) => <FaceOverlay geo={geo} item={item} map={framing.source} />
                  : undefined
            }
          >
            {(before.loading || !path) && (
              <div className="viewer-status" aria-live="polite">
                <Loader2 size={20} className="spin status-busy" aria-label="Loading image" />
              </div>
            )}
            <AnimatePresence>
              {!comparing && !editingFrame && (look || retouchKey) && hasView && (
                <motion.div
                  key="look-label"
                  className="compare-labels"
                  initial={{ opacity: 0 }}
                  animate={{ opacity: 1 }}
                  exit={{ opacity: 0 }}
                  transition={snappy}
                >
                  <span className="compare-label">
                    {retouchKey && retouchBusy && <Loader2 size={12} className="spin" aria-label="Retouching" />}
                    {[
                      retouchKey && retouch ? `${retouchLabel(retouch)} · ${subjects!.length} ${subjects!.length === 1 ? "person" : "people"}` : null,
                      look ? `${lookLabel(look)} look${look.strength < 100 ? ` · ${look.strength}%` : ""}` : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")}{" "}
                    · <kbd>Space</kbd> compares with the original
                  </span>
                </motion.div>
              )}
              {comparing && hasView && (
                <motion.div
                  key="labels"
                  className="compare-labels"
                  initial={{ opacity: 0 }}
                  animate={{ opacity: 1 }}
                  exit={{ opacity: 0 }}
                  transition={snappy}
                >
                  <span className="compare-label">Original</span>
                  <span className={`compare-label${after.error ? " is-error" : ""}`}>
                    {after.loading && <Loader2 size={12} className="spin" aria-hidden="true" />}
                    {after.error
                      ? after.error
                      : after.loading && !after.value
                        ? `Encoding ${formatName}…`
                        : resultLabel(after.value, item, formatName, settings)}
                  </span>
                </motion.div>
              )}
            </AnimatePresence>
            <SampleTip />
          </Viewer>
        ) : (
          <div className="canvas-empty canvas-welcome">
            <RestorePrompt />
            <motion.div
              className="totoy-hero"
              animate={isDragOver && !reduced ? { scale: 1.06 } : { scale: 1 }}
              transition={snappy}
            >
              <span className="totoy-rock" role="img" aria-label="Pictotoy's Totoy, grinning">
                <TotoyMark size={88} />
              </span>
            </motion.div>
            <h2>{isDragOver ? "Drop to add" : "Drop photos here"}</h2>
            <p>Photos, iPhone pictures, camera raws, PDFs and more. Nothing leaves this computer.</p>
            <div className="empty-actions">
              <button className="browse-button" type="button" onClick={onBrowseFiles}>
                <FolderOpen size={16} aria-hidden="true" />
                Choose photos
              </button>
              <button className="text-button" type="button" onClick={() => void useWorkspaceStore.getState().paste()}>
                <ClipboardPaste size={15} aria-hidden="true" />
                Paste ({MOD}V)
              </button>
            </div>
            <SampleButton />
            <section className="welcome-goals" aria-labelledby="welcome-goals-heading">
              <div className="welcome-goals-heading">
                <h3 id="welcome-goals-heading">What are you making?</h3>
                <span className="field-hint">Optional. Pick now or after you add photos.</span>
                <button className="link-button" type="button" onClick={showMoreOptions}>
                  More options
                </button>
              </div>
              <GoalCards big labelledBy="welcome-goals-heading" />
            </section>
            <p className="empty-keys">
              <kbd>?</kbd> shows the keyboard shortcuts · <kbd>{MOD}K</kbd> shows every command
            </p>
          </div>
        )}
        <motion.div
          className="drop-overlay"
          aria-hidden="true"
          initial={false}
          animate={{ opacity: isDragOver ? 1 : 0 }}
          transition={gentle}
        />
      </motion.div>
      </ContextMenu.Trigger>
        {item && (
          <ContextMenu.Portal>
            <ContextMenu.Content className="menu" aria-label="Preview actions">
              <MenuItem onSelect={() => setCompare((c) => !c)} shortcut="Space" disabled={!hasView}>
                {compare ? "Hide comparison" : "Compare with the result"}
              </MenuItem>
              <ContextMenu.Separator className="menu-separator" />
              <MenuItem onSelect={() => controls.current?.fit()} shortcut={`${MOD}0`} disabled={!hasView}>
                Fit to window
              </MenuItem>
              <MenuItem onSelect={() => controls.current?.actualSize()} shortcut={`${MOD}1`} disabled={!hasView}>
                Actual pixels
              </MenuItem>
              <MenuItem onSelect={() => controls.current?.zoomBy(2)} shortcut={`${MOD}+`} disabled={!hasView}>
                Zoom in
              </MenuItem>
              <MenuItem onSelect={() => controls.current?.zoomBy(0.5)} shortcut={`${MOD}−`} disabled={!hasView}>
                Zoom out
              </MenuItem>
              <ContextMenu.Separator className="menu-separator" />
              <MenuItem onSelect={() => revealFile(item.path)}>Show original in folder</MenuItem>
              <MenuItem onSelect={() => copyText(filePath(item.path), "Path")}>Copy path</MenuItem>
            </ContextMenu.Content>
          </ContextMenu.Portal>
        )}
      </ContextMenu.Root>

      <div className="preview-caption">
        {info ? (
          <>
            <span>Decoded by {info.decoder}</span>
            <span className="caption-separator" aria-hidden="true" />
            <span>
              {profile ? `Shown in ${space}, converted from ${profile}` : `No profile: shown as sRGB`}
              {before.value?.hdr ? " · HDR shown without tone mapping" : ""}
            </span>
          </>
        ) : (
          <span>No image selected</span>
        )}
      </div>
    </section>
  );
}

function colorLabel(inspection: Inspection) {
  const { metadata, info } = inspection;
  if (metadata.iccDescription) return metadata.iccDescription;
  if (metadata.icc) return "Embedded ICC profile";
  if (info.cicp) {
    const prim: Record<number, string> = { 1: "BT.709", 2: "Unspecified (sRGB)", 9: "BT.2020", 12: "Display P3" };
    const trc: Record<number, string> = { 13: "sRGB", 1: "BT.709", 16: "PQ", 18: "HLG", 8: "Linear", 2: "" };
    const t = trc[info.cicp.transfer];
    return `${prim[info.cicp.primaries] ?? `CICP ${info.cicp.primaries}`}${t ? ` · ${t}` : ""}`;
  }
  return "No profile (sRGB)";
}

function WarningList({ warnings, onSuggest }: { warnings: Warning[]; onSuggest: (w: Warning) => void }) {
  const formats = useWorkspaceStore((s) => s.formats);
  const cropFix = useCropSmallFix();
  const format = useWorkspaceStore((s) => s.settings.format);
  if (warnings.length === 0) return null;
  const order = { block: 0, warn: 1, info: 2 } as const;
  const sorted = [...warnings].sort((a, b) => order[a.severity] - order[b.severity]);
  return (
    <ul className="warning-list" aria-label="Before converting">
      {sorted.map((w) => {
        const target = formats.find((f) => f.id === w.suggestion);
        const offer = target && (w.suggestion !== format || w.kind === "chromaSubsampled");
        return (
          <li key={w.kind} className={`warning warning-${w.severity}`}>
            {w.severity === "info" ? (
              <Info size={14} aria-hidden="true" />
            ) : w.severity === "block" ? (
              <Ban size={14} aria-hidden="true" />
            ) : (
              <AlertTriangle size={14} aria-hidden="true" />
            )}
            <span>
              {w.message}
              {offer && (
                <>
                  {" "}
                  <button type="button" className="inline-action" onClick={() => onSuggest(w)}>
                    {w.kind === "chromaSubsampled" ? "Use lossless" : `Use ${target.name}`}
                  </button>
                </>
              )}
              {w.kind === "cropSmall" && (
                <>
                  {" "}
                  <button type="button" className="inline-action" onClick={cropFix.run}>
                    {cropFix.label}
                  </button>
                </>
              )}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

const INSPECTOR_TABS: { id: InspectorTab; label: string; icon: typeof Info }[] = [
  { id: "convert", label: "Convert", icon: SlidersHorizontal },
  { id: "frame", label: "Frame", icon: Crop },
  { id: "look", label: "Look", icon: Palette },
  { id: "retouch", label: "Retouch", icon: ScanFace },
  { id: "details", label: "Details", icon: Info },
];

/** The inspector's tabs. Arrow keys move between them, as in any tab list. */
function InspectorTabs({ frameOn, lookOn, retouchOn, issues }: { frameOn: boolean; lookOn: boolean; retouchOn: boolean; issues: number }) {
  const tab = useInspectorTab((s) => s.tab);
  const setTab = useInspectorTab((s) => s.setTab);
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const onKeyDown = (event: React.KeyboardEvent) => {
    const i = INSPECTOR_TABS.findIndex((x) => x.id === tab);
    const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: INSPECTOR_TABS.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const j = (next + INSPECTOR_TABS.length) % INSPECTOR_TABS.length;
    setTab(INSPECTOR_TABS[j].id);
    refs.current[j]?.focus();
  };
  return (
    <div className="inspector-tabs" role="tablist" aria-label="Settings" onKeyDown={onKeyDown}>
      {INSPECTOR_TABS.map(({ id, label, icon: Icon }, i) => {
        const active = id === tab;
        const badge = (id === "frame" && frameOn) || (id === "look" && lookOn) || (id === "retouch" && retouchOn) ? "on" : id === "details" && issues > 0 ? String(issues) : null;
        return (
          <button
            key={id}
            ref={(el) => {
              refs.current[i] = el;
            }}
            id={`inspector-tab-${id}`}
            type="button"
            role="tab"
            aria-selected={active}
            aria-controls={`inspector-panel-${id}`}
            tabIndex={active ? 0 : -1}
            className={`inspector-tab${active ? " is-active" : ""}`}
            onClick={() => setTab(id)}
          >
            <Icon size={15} aria-hidden="true" />
            {label}
            {badge === "on" && <span className="tab-dot" aria-label={id === "look" ? "(a look is on)" : id === "frame" ? "(cropped or turned)" : "(on)"} />}
            {badge && badge !== "on" && (
              <span className="tab-badge" aria-label={`(${badge} ${badge === "1" ? "issue" : "issues"})`}>
                {badge}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}

function Inspector() {
  const inView = {
    look: useWorkspaceStore((s) => editsInView(s).look),
    retouch: useWorkspaceStore((s) => editsInView(s).retouch),
    frame: useWorkspaceStore((s) => editsInView(s).frame),
  };
  const formats = useWorkspaceStore((s) => s.formats);
  const items = useWorkspaceStore((s) => s.items);
  const selected = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const settings = useWorkspaceStore((s) => s.settings);
  const output = useWorkspaceStore((s) => s.output);
  const setFormat = useWorkspaceStore((s) => s.setFormat);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  const updateOutput = useWorkspaceStore((s) => s.updateOutput);

  const spec = formats.find((f) => f.id === settings.format);
  const writable = formats.filter((f) => f.write);
  const unwritable = formats.filter((f) => !f.write);
  const blocked = items.filter((i) => i.warnings.some((w) => w.severity === "block"));
  const lossy = spec ? !spec.lossless || !settings.lossless : false;

  const batchWarnings = useMemo(() => {
    const kinds = new Set<string>();
    for (const item of items) for (const w of item.warnings) if (w.severity !== "info") kinds.add(w.kind);
    return kinds.size;
  }, [items]);

  const suggest = (w: Warning) => {
    if (w.kind === "chromaSubsampled") updateSettings({ lossless: true });
    else if (w.suggestion) setFormat(w.suggestion);
  };

  const chooseFolder = chooseOutputFolder;
  const retry = useWorkspaceStore((s) => s.retry);
  const tab = useInspectorTab((s) => s.tab);
  const setTab = useInspectorTab((s) => s.setTab);
  const moreOptions = useLayout((s) => s.moreOptions);
  const selectedIssues = selected ? selected.warnings.filter((w) => w.severity !== "info").length + (selected.status === "failed" ? 1 : 0) : 0;

  return (
    <aside className="inspector-panel" aria-label="Settings">
      <InspectorResizer />
      <InspectorTabs frameOn={!isIdentity(inView.frame)} lookOn={inView.look !== null} retouchOn={inView.retouch !== null} issues={selectedIssues} />

      <div
        className="inspector-content"
        role="tabpanel"
        id={`inspector-panel-${tab}`}
        aria-labelledby={`inspector-tab-${tab}`}
        tabIndex={-1}
      >
        {tab === "convert" && (
          <>
            <GoalSection />

            <div id="more-options" className="more-options" hidden={!moreOptions}>
            <PresetSection />

            <section className="setting-section">
              <label className="field-label" htmlFor="format-select">
                Format
              </label>
              <div className="select-wrap">
                <select id="format-select" value={settings.format} onChange={(e) => setFormat(e.target.value as typeof settings.format)}>
                  {writable.map((f) => (
                    <option key={f.id} value={f.id}>
                      {f.name}
                    </option>
                  ))}
                  {unwritable.length > 0 && (
                    <optgroup label="Read only">
                      {unwritable.map((f) => (
                        <option key={f.id} value={f.id} disabled title={f.note ?? undefined}>
                          {f.name}
                        </option>
                      ))}
                    </optgroup>
                  )}
                </select>
                <ChevronDown size={15} aria-hidden="true" />
              </div>
              {spec && (
                <p className="field-hint">
                  {[
                    spec.bitDepths.length > 1 || spec.float
                      ? `Up to ${spec.float ? "32-bit float" : `${spec.bitDepths[spec.bitDepths.length - 1]}-bit`}`
                      : `${spec.bitDepths[0]}-bit`,
                    spec.alpha ? "transparency" : "no transparency",
                    spec.palette && "256 colors",
                    spec.animation && "animation",
                    spec.lossless && spec.lossy ? "lossless or lossy" : spec.lossless ? "lossless" : "lossy",
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
              )}

              {spec?.lossless && spec.lossy && (
                <Segmented
                  label="Compression"
                  options={[
                    { value: true, label: "Lossless" },
                    { value: false, label: "Lossy" },
                  ]}
                  value={settings.lossless}
                  onChange={(lossless) => updateSettings({ lossless })}
                />
              )}

              {lossy && (
                <div className="quality-control">
                  <div className="setting-row">
                    <label className="field-label" htmlFor="quality-range">
                      Quality
                    </label>
                    <span className="numeric-value">{settings.quality}</span>
                  </div>
                  <input
                    id="quality-range"
                    className="range-input"
                    type="range"
                    min="50"
                    max="100"
                    value={settings.quality}
                    onChange={(e) => updateSettings({ quality: Number(e.target.value) })}
                  />
                  <div className="range-labels">
                    <span>Smaller file</span>
                    <span>Higher detail</span>
                  </div>
                </div>
              )}
            </section>

            <SizeSection />

            <UpscaleSection />

            <VersionsSection />

            <section className="setting-section">
              <p className="field-label">Metadata</p>
              <Toggle checked={settings.keepMetadata} onChange={(v) => updateSettings({ keepMetadata: v })} label="Keep EXIF and XMP" />
              <Toggle
                checked={settings.stripGps}
                disabled={!settings.keepMetadata}
                onChange={(v) => updateSettings({ stripGps: v })}
                label="Remove GPS location"
              />
              <p className="field-hint">The color profile is always kept so colors stay accurate.</p>
            </section>

            </div>

            <WatchSection />

            <section className="setting-section">
              <p className="field-label">Save to</p>
              <div className="destination">
                <span className="truncate" title={output.dir ?? undefined}>
                  {output.dir ?? "Next to the originals"}
                </span>
                <button type="button" className="text-button" onClick={chooseFolder}>
                  Change…
                </button>
                {output.dir && (
                  <button type="button" className="text-button" onClick={() => updateOutput({ dir: null })}>
                    Reset
                  </button>
                )}
              </div>
              <label className="field-label field-label-spaced" htmlFor="name-template">
                File name
              </label>
              <input
                id="name-template"
                className="text-input"
                value={output.template}
                spellCheck={false}
                onChange={(e) => updateOutput({ template: e.target.value })}
                aria-describedby="name-template-hint"
              />
              <p className="field-hint" id="name-template-hint">
                <code>{"{name}"}</code> original name · <code>{"{w}"}</code> <code>{"{h}"}</code> size ·{" "}
                <code>{"{format}"}</code>
              </p>
              <label className="field-label field-label-spaced" htmlFor="conflict-select">
                If the file exists
              </label>
              <div className="select-wrap">
                <select
                  id="conflict-select"
                  value={output.conflict}
                  onChange={(e) => updateOutput({ conflict: e.target.value as typeof output.conflict })}
                >
                  <option value="rename">Keep both (add a number)</option>
                  <option value="skip">Skip</option>
                  <option value="overwrite">Replace</option>
                </select>
                <ChevronDown size={15} aria-hidden="true" />
              </div>
              <Toggle checked={settings.verify} onChange={(v) => updateSettings({ verify: v })} label="Verify output after saving" />
            </section>
          </>
        )}

        {tab === "frame" && <FramePanel />}

        {tab === "look" && <LookPanel />}

        {tab === "retouch" && <RetouchPanel />}

        {tab === "details" && (
          <>
            {!selected && <p className="field-hint details-empty">Select an image in the queue to see its size, color, metadata and what converting it changes.</p>}
            {selected?.inspection && (
              <section className="setting-section">
                <p className="field-label">Selected image</p>
                <dl className="facts">
                  <dt>Size</dt>
                  <dd>
                    {selected.inspection.info.width} × {selected.inspection.info.height}
                  </dd>
                  <dt>Depth</dt>
                  <dd>
                    {selected.inspection.info.float ? "32-bit float" : `${selected.inspection.info.bitDepth}-bit`}
                    {selected.inspection.info.grayscale ? " gray" : ""}
                    {selected.inspection.info.alpha ? " + alpha" : ""}
                    {selected.inspection.info.cmyk ? " (from CMYK)" : ""}
                  </dd>
                  {selected.inspection.info.frames > 1 && (
                    <>
                      <dt>Frames</dt>
                      <dd>{selected.inspection.info.frames}</dd>
                    </>
                  )}
                  {selected.inspection.info.pages != null && selected.inspection.info.pages > 1 && (
                    <>
                      <dt>Pages</dt>
                      <dd>{selected.inspection.info.pages}</dd>
                    </>
                  )}
                  {selected.inspection.info.renderedDpi != null && (
                    <>
                      <dt>Rendered</dt>
                      <dd>At {selected.inspection.info.renderedDpi} dpi</dd>
                    </>
                  )}
                  <dt>Color</dt>
                  <dd className="truncate" title={colorLabel(selected.inspection)}>
                    {colorLabel(selected.inspection)}
                  </dd>
                  <dt>Metadata</dt>
                  <dd>
                    {[
                      selected.inspection.metadata.exif && "EXIF",
                      selected.inspection.metadata.xmp && "XMP",
                      selected.inspection.metadata.gps && "GPS",
                    ]
                      .filter(Boolean)
                      .join(" · ") || "None"}
                  </dd>
                </dl>
                <WarningList warnings={selected.warnings} onSuggest={suggest} />
              </section>
            )}

            {selected?.report?.verify && <VerifyPanel item={selected} />}
            {selected?.status === "failed" && selected.error && (
              <section className="setting-section">
                <p className="warning warning-block" role="alert">
                  <CircleAlert size={14} aria-hidden="true" />
                  <span title={selected.error.detail}>{selected.error.message}</span>
                </p>
                {selected.error.detail && <p className="field-hint error-detail">{selected.error.detail}</p>}
                {isRetryable(selected) && (
                  <button type="button" className="text-button" onClick={() => void retry([selected.id])}>
                    <RotateCcw size={14} aria-hidden="true" />
                    Retry
                  </button>
                )}
              </section>
            )}
          </>
        )}
      </div>

      <div className="inspector-footer">
        {(batchWarnings > 0 || blocked.length > 0) && (
          <p className="footer-note">
            <AlertTriangle size={14} aria-hidden="true" />
            {blocked.length > 0
              ? `${blocked.length} ${blocked.length === 1 ? "photo needs" : "photos need"} a different format and will be skipped.`
              : "Some photos will lose detail. Select one to see what changes."}
            {selected && tab !== "details" && (
              <button type="button" className="text-button footer-link" onClick={() => setTab("details")}>
                Review
              </button>
            )}
          </p>
        )}
        <RunFooter formatName={spec?.name ?? ""} />
      </div>
    </aside>
  );
}

/** The inspector's left edge: drag it (or use the arrow keys) to make the panel wider or narrower. */
function InspectorResizer() {
  const width = useLayout((s) => s.inspectorWidth);
  const setLayout = useLayout((s) => s.set);
  const start = useRef<{ x: number; width: number } | null>(null);
  return (
    <div
      className="inspector-resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label="Settings panel width"
      aria-valuenow={width}
      aria-valuemin={INSPECTOR_WIDTH.min}
      aria-valuemax={INSPECTOR_WIDTH.max}
      tabIndex={0}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, width };
      }}
      onPointerMove={(e) => {
        if (start.current) setLayout({ inspectorWidth: start.current.width + start.current.x - e.clientX });
      }}
      onPointerUp={() => (start.current = null)}
      onPointerCancel={() => (start.current = null)}
      onDoubleClick={() => setLayout({ inspectorWidth: INSPECTOR_WIDTH.initial })}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 48 : 16;
        if (e.key === "ArrowLeft") setLayout({ inspectorWidth: width + step });
        else if (e.key === "ArrowRight") setLayout({ inspectorWidth: width - step });
        else if (e.key === "Home") setLayout({ inspectorWidth: INSPECTOR_WIDTH.max });
        else if (e.key === "End") setLayout({ inspectorWidth: INSPECTOR_WIDTH.min });
        else return;
        e.preventDefault();
      }}
    />
  );
}

function RunFooter({ formatName }: { formatName: string }) {
  const items = useWorkspaceStore((s) => s.items);
  const paused = useWorkspaceStore((s) => s.paused);
  const convert = useWorkspaceStore((s) => s.convert);
  const retry = useWorkspaceStore((s) => s.retry);
  const pause = useWorkspaceStore((s) => s.pause);
  const resume = useWorkspaceStore((s) => s.resume);
  const cancelAll = useWorkspaceStore((s) => s.cancelAll);
  const finished = useWorkspaceStore((s) => s.finished);
  const goal = useGoal();
  const snappy = useSpring("snappy");

  const run = items.filter((i) => i.inRun);
  const pending = items.filter(isPending);
  const more = pending.filter((i) => !i.inRun);
  const again = items.filter(isRunnable);
  const active = run.filter(isActive);
  const count = (status: QueueItem["status"]) => run.filter((i) => i.status === status).length;
  const progress = run.length ? run.reduce((sum, i) => sum + (isActive(i) ? (i.progress ?? 0) : 1), 0) / run.length : 0;
  const retryable = run.filter((i) => (i.status === "failed" || i.status === "cancelled") && i.inspection);

  // Enter converts whatever is ready (unless a control has focus).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const tag = (event.target as HTMLElement).tagName;
      if (event.key === "Enter" && !isTyping(event) && tag !== "BUTTON" && !(event.target as HTMLElement).getAttribute("role") && pending.length) {
        void convert();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const summary = [
    count("done") && `${count("done")} converted`,
    count("skipped") && `${count("skipped")} skipped`,
    count("failed") && `${count("failed")} failed`,
    count("cancelled") && `${count("cancelled")} cancelled`,
  ].filter(Boolean);

  return (
    <AnimatePresence mode="popLayout" initial={false}>
      {active.length > 0 ? (
        <motion.div
          key="running"
          className="run-status"
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          transition={snappy}
        >
          <div className="run-row">
            <span className="run-label" aria-live="polite">
              {paused ? "Paused" : "Converting"}{" "}
              <span className="numeric-value">
                {run.length - active.length} of {run.length}
              </span>
            </span>
            <div className="run-controls">
              <Hint label={paused ? "Resume" : "Pause"}>
                <button
                  className="icon-button"
                  type="button"
                  onClick={paused ? resume : pause}
                  aria-label={paused ? "Resume" : "Pause"}
                >
                  {paused ? <Play size={14} aria-hidden="true" /> : <Pause size={14} aria-hidden="true" />}
                </button>
              </Hint>
              <Hint label="Cancel (Esc)">
                <button className="icon-button" type="button" onClick={cancelAll} aria-label="Cancel conversion">
                  <Square size={14} aria-hidden="true" />
                </button>
              </Hint>
            </div>
          </div>
          <ProgressBar value={progress} label="Overall progress" muted={paused} />
          {more.length > 0 && (
            <button className="text-button" type="button" onClick={() => void convert()}>
              Also convert {more.length} more
            </button>
          )}
        </motion.div>
      ) : (
        <motion.div
          key="idle"
          className="run-status"
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -8 }}
          transition={snappy}
        >
          {summary.length > 0 && (
            <div className="run-row">
              <span className="run-label run-done" role="status">
                {finished && count("failed") === 0 && <DoneMoment key={finished.at} at={finished.at} ms={finished.ms} />}
                {summary.join(" · ")}
              </span>
              {retryable.length > 0 && (
                <button className="text-button" type="button" onClick={() => void retry(retryable.map((i) => i.id))}>
                  <RotateCcw size={14} aria-hidden="true" />
                  Retry {retryable.length === run.length ? "" : retryable.length}
                </button>
              )}
            </div>
          )}
          <button
            className="convert-button"
            type="button"
            disabled={again.length === 0}
            onClick={() => void convert(pending.length === 0)}
          >
            <ArrowDownToLine size={16} aria-hidden="true" />
            {pending.length > 0
              ? goal
                ? goal.action(pending.length === 1 ? "1 photo" : `${pending.length} photos`)
                : `Convert ${pending.length} ${pending.length === 1 ? "photo" : "photos"} to ${formatName}`
              : again.length > 0
                ? `Convert all ${again.length} again to ${formatName}`
                : `Convert to ${formatName}`}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/** Runs longer than this end with the Totoy's wobble. */
const WOBBLE_AFTER_MS = 3000;

/**
 * The Totoy's second moment: one wobble when a long batch finishes without failures. Never on
 * errors, never looping; the summary next to it says the same in words.
 */
function DoneMoment({ at, ms }: { at: number; ms: number }) {
  const wobble = useSpring("wobble");
  // Only right as the run ends: not when the footer is drawn again later.
  const [fresh] = useState(() => Date.now() - at < 2000 && ms > WOBBLE_AFTER_MS);
  if (!fresh) return null;
  return (
    <motion.span className="done-totoy" aria-hidden="true" initial={{ rotate: WOBBLE_FROM }} animate={{ rotate: 0 }} transition={wobble}>
      <TotoyMark size={20} />
    </motion.span>
  );
}

const UPSCALE_DEFAULT: UpscaleSettings = { factor: 2, model: "photo", denoise: 100 };

function UpscaleSection() {
  const upscale = useWorkspaceStore((s) => s.settings.upscale);
  const upscaler = useWorkspaceStore((s) => s.upscaler);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  // Turning upscaling off and on again restores the previous choices.
  const last = useRef<UpscaleSettings>(UPSCALE_DEFAULT);
  const ai = upscaler?.available ?? false;

  const toggle = (on: boolean) => {
    if (!on) {
      if (upscale) last.current = upscale;
      updateSettings({ upscale: null });
      return;
    }
    const next = { ...last.current };
    if (next.model !== "lanczos" && !ai) next.model = "lanczos";
    updateSettings({ upscale: next });
  };
  const change = (patch: Partial<UpscaleSettings>) => upscale && updateSettings({ upscale: { ...upscale, ...patch } });
  const status = !upscaler
    ? "Checking for a compatible GPU…"
    : ai
      ? `AI runs on ${upscaler.gpus[0] ?? "the GPU"}.`
      : (upscaler.reason ?? "AI upscaling is unavailable.");

  return (
    <section className="setting-section" aria-label="Upscale">
      <p className="field-label">Upscale</p>
      <Toggle checked={upscale !== null} onChange={toggle} label="Upscale before saving" />
      {upscale && (
        <>
          <Segmented
            label="Upscale factor"
            options={([2, 3, 4] as const).map((factor) => ({ value: factor, label: `${factor}×` }))}
            value={upscale.factor}
            onChange={(factor) => change({ factor })}
          />
          <label className="field-label field-label-spaced" htmlFor="upscale-model">
            Method
          </label>
          <div className="select-wrap">
            <select
              id="upscale-model"
              value={upscale.model}
              onChange={(e) => change({ model: e.target.value as UpscaleModel })}
            >
              <option value="photo" disabled={!ai}>
                AI · Photo (Real-ESRGAN)
              </option>
              <option value="illustration" disabled={!ai}>
                AI · Illustration (Real-ESRGAN anime)
              </option>
              <option value="lanczos">Lanczos3 (no AI)</option>
            </select>
            <ChevronDown size={15} aria-hidden="true" />
          </div>
          {upscale.model !== "lanczos" && (
            <div className="quality-control">
              <div className="setting-row">
                <label className="field-label" htmlFor="denoise-range">
                  Denoise
                </label>
                <span className="numeric-value">{upscale.denoise}%</span>
              </div>
              <input
                id="denoise-range"
                className="range-input"
                type="range"
                min="0"
                max="100"
                step="5"
                value={upscale.denoise}
                onChange={(e) => change({ denoise: Number(e.target.value) })}
              />
              <div className="range-labels">
                <span>Keep grain</span>
                <span>Remove noise</span>
              </div>
            </div>
          )}
          <p className="field-hint">{status}</p>
        </>
      )}
    </section>
  );
}

function PresetSection() {
  const formats = useWorkspaceStore((s) => s.formats);
  const settings = useWorkspaceStore((s) => s.settings);
  const custom = useWorkspaceStore((s) => s.customPresets);
  const applySettings = useWorkspaceStore((s) => s.applySettings);
  const savePreset = useWorkspaceStore((s) => s.savePreset);
  const deletePreset = useWorkspaceStore((s) => s.deletePreset);
  const notify = useWorkspaceStore((s) => s.notify);
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const presets = [...BUILT_IN_PRESETS, ...custom];
  const active = matchPreset([...custom, ...BUILT_IN_PRESETS], formats, settings);

  const save = (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return;
    savePreset(trimmed);
    notify(`Saved the preset “${trimmed}”.`);
    setNaming(false);
    setName("");
  };

  return (
    <section className="setting-section" aria-label="Preset">
      <label className="field-label" htmlFor="preset-select">
        Preset
      </label>
      <div className="preset-row">
        <div className="select-wrap">
          <select
            id="preset-select"
            value={active?.id ?? ""}
            onChange={(e) => {
              const preset = presets.find((p) => p.id === e.target.value);
              if (preset) applySettings(preset.settings(formats));
            }}
          >
            {!active && (
              <option value="" disabled>
                Custom settings
              </option>
            )}
            <optgroup label="Built in">
              {BUILT_IN_PRESETS.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </optgroup>
            {custom.length > 0 && (
              <optgroup label="Yours">
                {custom.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </optgroup>
            )}
          </select>
          <ChevronDown size={15} aria-hidden="true" />
        </div>
        {active?.custom ? (
          <Hint label="Delete this preset">
            <button
              className="icon-button"
              type="button"
              aria-label={`Delete preset ${active.name}`}
              onClick={() => {
                deletePreset(active.id);
                notify(`Deleted the preset “${active.name}”.`);
              }}
            >
              <Trash2 size={16} aria-hidden="true" />
            </button>
          </Hint>
        ) : (
          <Hint label={active ? "These settings are already a preset" : "Save these settings as a preset"}>
            <button
              className="icon-button"
              type="button"
              aria-label="Save these settings as a preset"
              aria-expanded={naming}
              disabled={!!active}
              onClick={() => setNaming(true)}
            >
              <BookmarkPlus size={16} aria-hidden="true" />
            </button>
          </Hint>
        )}
      </div>
      {naming && !active ? (
        <form className="preset-save" onSubmit={save}>
          <input
            className="text-input"
            autoFocus
            aria-label="Preset name"
            placeholder="Preset name"
            value={name}
            maxLength={60}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                setNaming(false);
              }
            }}
          />
          <button type="submit" className="text-button" disabled={!name.trim()}>
            Save
          </button>
          <button type="button" className="text-button" onClick={() => setNaming(false)}>
            Cancel
          </button>
        </form>
      ) : (
        <p className="field-hint">{active ? active.description : "Your own mix of settings. Save it to use it again."}</p>
      )}
    </section>
  );
}

const SIZE_CHOICES = [1080, 2048, 3840] as const;

function SizeSection() {
  const maxEdge = useWorkspaceStore((s) => s.settings.maxEdge);
  const upscale = useWorkspaceStore((s) => s.settings.upscale);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  const last = useRef(2048);
  const [draft, setDraft] = useState(String(maxEdge ?? last.current));
  useEffect(() => {
    if (maxEdge !== null) setDraft(String(maxEdge));
  }, [maxEdge]);

  const toggle = (on: boolean) => {
    if (on) updateSettings({ maxEdge: last.current });
    else {
      if (maxEdge !== null) last.current = maxEdge;
      updateSettings({ maxEdge: null });
    }
  };
  const commit = () => {
    const value = Math.round(Number(draft));
    if (Number.isFinite(value) && value >= 16 && value <= 65535) updateSettings({ maxEdge: value });
    else setDraft(String(maxEdge ?? last.current));
  };

  return (
    <section className="setting-section" aria-label="Size">
      <p className="field-label">Size</p>
      <Toggle checked={maxEdge !== null} onChange={toggle} label="Limit the long edge" />
      {maxEdge !== null && (
        <>
          <Segmented
            label="Long edge"
            options={[
              ...SIZE_CHOICES.map((v) => ({ value: String(v), label: `${v}` })),
              ...(SIZE_CHOICES.includes(maxEdge as (typeof SIZE_CHOICES)[number]) ? [] : [{ value: String(maxEdge), label: String(maxEdge) }]),
            ]}
            value={String(maxEdge)}
            onChange={(v) => updateSettings({ maxEdge: Number(v) })}
          />
          <div className="size-input-row">
            <label className="field-label" htmlFor="max-edge">
              Long edge
            </label>
            <input
              id="max-edge"
              className="text-input size-input"
              type="number"
              inputMode="numeric"
              min={16}
              max={65535}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onBlur={commit}
              onKeyDown={(e) => e.key === "Enter" && commit()}
              aria-describedby="max-edge-hint"
            />
            <span className="muted">px</span>
          </div>
          <p className="field-hint" id="max-edge-hint">
            Larger images shrink with Lanczos3 in linear light{upscale ? ", after upscaling" : ""}; smaller ones keep their size.
          </p>
        </>
      )}
    </section>
  );
}

function VerifyPanel({ item }: { item: QueueItem }) {
  const report = item.report!;
  const v = report.verify!;
  const ratio = report.bytesOut / report.bytesIn;
  const row = (label: string, kept: { source: boolean; output: boolean }) =>
    kept.source ? (
      <>
        <dt>{label}</dt>
        <dd className={kept.output ? "status-ok" : "status-warn"}>{kept.output ? "Kept" : "Not kept"}</dd>
      </>
    ) : null;
  return (
    <section className="setting-section" aria-label="Verification">
      <p className="field-label label-with-icon">
        <CheckCircle2 size={14} className="status-ok" aria-hidden="true" /> Last conversion verified
      </p>
      <dl className="facts">
        <dt>Saved as</dt>
        <dd className="truncate" title={report.output ?? undefined}>
          {report.output?.split(/[\\/]/).pop()}
        </dd>
        <dt>Size</dt>
        <dd>
          {formatBytes(report.bytesOut)} <span className="muted">({ratio < 1 ? `${Math.round((1 - ratio) * 100)}% smaller` : `${ratio.toFixed(1)}×`})</span>
        </dd>
        <dt>Pixels</dt>
        <dd>
          {v.width} × {v.height}, {v.bitDepth}-bit{v.alpha ? " + alpha" : ""}
        </dd>
        <dt>Fidelity</dt>
        <dd>{v.pixelsIdentical ? "Bit-exact" : `${v.psnr?.toFixed(1)} dB PSNR`}</dd>
        {v.frames && (
          <>
            <dt>Frames</dt>
            <dd className={v.frames[0] === v.frames[1] ? "status-ok" : "status-warn"}>
              {v.frames[1]} of {v.frames[0]}
            </dd>
          </>
        )}
        {row("Profile", v.icc)}
        {row("EXIF", v.exif)}
        {row("XMP", v.xmp)}
        {v.gps.source && (
          <>
            <dt>GPS</dt>
            <dd>{v.gps.output ? "Kept" : "Removed"}</dd>
          </>
        )}
      </dl>
    </section>
  );
}

export default App;
