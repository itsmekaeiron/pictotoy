import { AnimatePresence, Reorder, motion, useReducedMotion, useSpring as useSpringValue } from "motion/react";
import * as Tooltip from "@radix-ui/react-tooltip";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  AlertTriangle,
  ArrowDownToLine,
  Ban,
  Check,
  CheckCircle2,
  ChevronDown,
  CircleAlert,
  Clock,
  Columns2,
  FileImage,
  FolderOpen,
  FolderPlus,
  ImagePlus,
  Info,
  ListX,
  Loader2,
  Pause,
  Play,
  RotateCcw,
  Square,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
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
import { springs, useSpring } from "./motion";
import { isActive, isPending, isRunnable, pageOf, useWorkspaceStore, type QueueItem } from "./store";
import { Hint, Titlebar, detectPlatform } from "./Titlebar";
import { displaySpace } from "./viewer/tiles";
import { Viewer, type ViewerControls } from "./viewer/Viewer";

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

/** True when a key press belongs to a text field or control rather than to the app. */
function isTyping(event: KeyboardEvent) {
  const target = event.target as HTMLElement;
  return ["INPUT", "SELECT", "TEXTAREA"].includes(target.tagName) || target.isContentEditable;
}

function App() {
  const formats = useWorkspaceStore((s) => s.formats);
  const init = useWorkspaceStore((s) => s.init);
  const addPaths = useWorkspaceStore((s) => s.addPaths);
  const [isDragOver, setIsDragOver] = useState(false);

  useEffect(() => (inDesktopApp ? init() : undefined), [init]);

  // Native drag-and-drop: the webview hands us real file paths (folders included).
  useEffect(() => {
    if (!inDesktopApp) return;
    const unlisten = getCurrentWebview().onDragDropEvent((event) => {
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
      if (mod && key === "o") {
        event.preventDefault();
        void (event.shiftKey ? browseFolder() : browseFiles());
        return;
      }
      if (isTyping(event)) return;
      if (mod && key === "z" && !event.shiftKey) {
        event.preventDefault();
        store.undo();
      } else if ((event.key === "Delete" || event.key === "Backspace") && store.selectedId) {
        event.preventDefault();
        store.removeItem(store.selectedId);
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        const delta = event.key === "ArrowUp" ? -1 : 1;
        if (event.altKey) store.moveSelected(delta);
        else store.selectAdjacent(delta);
      } else if (event.key === "Escape" && store.batchIds.length > 0) {
        store.cancelAll();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <Tooltip.Provider delayDuration={400}>
      <main className="app-shell">
        <Titlebar platform={PLATFORM} />
        {inDesktopApp ? (
          <section className="workspace" aria-label="Image conversion workspace">
            <Queue onBrowseFiles={browseFiles} onBrowseFolder={browseFolder} />
            <Canvas isDragOver={isDragOver} onBrowseFiles={browseFiles} />
            <Inspector />
          </section>
        ) : (
          <div className="browser-notice">
            <Info size={16} aria-hidden="true" />
            Pictotoy reads and writes files through the desktop app. Run <code>npm run tauri dev</code>.
          </div>
        )}
      </main>
    </Tooltip.Provider>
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
  reading: "Reading",
  decoding: "Decoding",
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
      return item.paused ? "Paused" : `${STAGE_LABEL[item.stage ?? "reading"]}…`;
    case "done":
      return item.report ? `Saved · ${formatBytes(item.report.bytesOut)}` : "Saved";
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

function QueueRow({ item, index, onDragStart }: { item: QueueItem; index: number; onDragStart: () => void }) {
  const selected = useWorkspaceStore((s) => s.selectedId === item.id);
  const paused = useWorkspaceStore((s) => s.paused);
  const removeItem = useWorkspaceStore((s) => s.removeItem);
  const selectItem = useWorkspaceStore((s) => s.selectItem);
  const retry = useWorkspaceStore((s) => s.retry);
  const reduced = useReducedMotion();
  const snappy = useSpring("snappy");
  const smooth = useSpring("smooth");
  const active = isActive(item);
  const canRetry = (item.status === "failed" || item.status === "cancelled") && !!item.inspection;

  return (
    <Reorder.Item
      value={item}
      id={item.id}
      onDragStart={onDragStart}
      // New files fly in from the canvas side; a small per-row delay lets a drop read as a stream.
      initial={reduced ? { opacity: 0 } : { opacity: 0, x: 48, scale: 0.97 }}
      animate={{ opacity: 1, x: 0, scale: 1, transition: { ...smooth, delay: reduced ? 0 : Math.min(index, 12) * 0.02 } }}
      exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.97, height: 0, transition: snappy }}
      whileDrag={reduced ? undefined : { scale: 1.02 }}
      transition={snappy}
      className={`queue-item${selected ? " is-selected" : ""}${item.status === "failed" || item.status === "unreadable" ? " is-failed" : ""}`}
    >
      <button
        type="button"
        className="queue-item-main"
        onClick={() => selectItem(item.id)}
        aria-pressed={selected}
        title={item.path}
      >
        {item.thumbUrl ? (
          <img className="queue-thumbnail" src={item.thumbUrl} alt="" draggable={false} />
        ) : (
          <span className="queue-thumbnail" aria-hidden="true" />
        )}
        <span className="queue-file-copy">
          <span className="queue-file-name">{item.name}</span>
          <span className="queue-file-meta" title={item.error?.detail}>
            {metaLine(item, paused)}
          </span>
        </span>
        <span className="queue-status">
          <StatusIcon item={item} />
        </span>
      </button>
      <div className="queue-actions">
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
}

function Queue({ onBrowseFiles, onBrowseFolder }: { onBrowseFiles: () => void; onBrowseFolder: () => void }) {
  const items = useWorkspaceStore((s) => s.items);
  const reorder = useWorkspaceStore((s) => s.reorder);
  const beginReorder = useWorkspaceStore((s) => s.beginReorder);
  const clearQueue = useWorkspaceStore((s) => s.clearQueue);

  return (
    <aside className="queue-panel" aria-label="File queue">
      <div className="panel-heading">
        <div>
          <p className="eyebrow">QUEUE</p>
          <h1>
            Files <span className="count-badge">{items.length}</span>
          </h1>
        </div>
        <div className="heading-actions">
          <Hint label={`Clear queue (${MOD}Z to undo)`}>
            <button
              className="icon-button"
              type="button"
              onClick={clearQueue}
              disabled={items.length === 0}
              aria-label="Clear queue"
            >
              <ListX size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Add folder (${MOD}Shift+O)`}>
            <button className="icon-button" type="button" onClick={onBrowseFolder} aria-label="Add folder">
              <FolderPlus size={16} aria-hidden="true" />
            </button>
          </Hint>
          <Hint label={`Add images (${MOD}O)`}>
            <button className="icon-button" type="button" onClick={onBrowseFiles} aria-label="Add images">
              <ImagePlus size={16} aria-hidden="true" />
            </button>
          </Hint>
        </div>
      </div>

      <motion.div className="queue-content" layoutScroll>
        {items.length === 0 ? (
          <div className="queue-empty">
            <div className="empty-icon">
              <FileImage size={18} aria-hidden="true" />
            </div>
            <p className="empty-title">No images yet</p>
            <p className="empty-copy">Add images or a whole folder. Subfolders are included.</p>
            <button className="text-button" type="button" onClick={onBrowseFiles}>
              <FolderOpen size={15} aria-hidden="true" />
              Browse files
            </button>
          </div>
        ) : (
          <Reorder.Group
            axis="y"
            values={items}
            onReorder={reorder}
            className="queue-list"
            aria-label="Queued images. Drag or press Alt+Arrow keys to reorder."
          >
            <AnimatePresence initial={false}>
              {items.map((item, index) => (
                <QueueRow key={item.id} item={item} index={index} onDragStart={beginReorder} />
              ))}
            </AnimatePresence>
          </Reorder.Group>
        )}
      </motion.div>

      <div className="queue-footer">
        <button className="subtle-button" type="button" onClick={onBrowseFiles}>
          <ImagePlus size={15} aria-hidden="true" />
          Add images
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
  // Upscaled pixels differ from the source by design; fidelity compares against the upscaled image.
  const upscaled = settings.upscale ? `Upscaled ${settings.upscale.factor}×` : null;
  const vs = upscaled && fidelity ? `${fidelity} vs. upscaled` : fidelity;
  return [upscaled, `${formatName} ${mode}`, size, vs].filter(Boolean).join(" · ");
}

function Canvas({ isDragOver, onBrowseFiles }: { isDragOver: boolean; onBrowseFiles: () => void }) {
  const item = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const settings = useWorkspaceStore((s) => s.settings);
  const formats = useWorkspaceStore((s) => s.formats);
  const reduced = useReducedMotion();
  const smooth = useSpring("smooth");
  const snappy = useSpring("snappy");
  const gentle = useSpring("gentle");
  const [compare, setCompare] = useState(false);
  const [zoom, setZoom] = useState({ percent: 100, fitted: true });
  const [reload, setReload] = useState(0);
  const [before, setBefore] = useState<Loadable<ViewInfo>>(idle);
  const [after, setAfter] = useState<Loadable<AfterView>>(idle);
  const controls = useRef<ViewerControls | null>(null);
  const path = item?.inspection ? item.path : null;
  const settingsKey = JSON.stringify(settings);
  const saved =
    item?.status === "done" && item.report?.output && item.convertedWith === settingsKey ? item.report.output : null;
  const formatName = formats.find((f) => f.id === settings.format)?.name ?? settings.format.toUpperCase();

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
          : ipc.openResultView(path, settings, displaySpace).then((r) => ({ ...r, saved: false }));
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
  }, []);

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
          </div>
        ) : item ? (
          <Viewer
            before={before.value ?? null}
            after={compare ? (after.value?.view ?? null) : null}
            compare={compare}
            fitKey={item.id}
            controls={controls}
            onZoom={(percent, fitted) => setZoom({ percent, fitted })}
            onExpired={() => setReload((r) => r + 1)}
            compareLabel={`Original on the left, ${resultLabel(after.value, item, formatName, settings)} on the right`}
          >
            {(before.loading || !path) && (
              <div className="viewer-status" aria-live="polite">
                <Loader2 size={20} className="spin status-busy" aria-label="Loading image" />
              </div>
            )}
            <AnimatePresence>
              {compare && hasView && (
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
          </Viewer>
        ) : (
          <div className="canvas-empty">
            <motion.div
              className="canvas-empty-mark"
              animate={isDragOver && !reduced ? { scale: 1.06 } : { scale: 1 }}
              transition={snappy}
            >
              <ImagePlus size={24} aria-hidden="true" />
            </motion.div>
            <h2>{isDragOver ? "Drop to add" : "Drop images or folders here"}</h2>
            <p>Photos, camera raws, PDFs, SVGs, PSDs, icons and more. Nothing leaves this computer.</p>
            <button className="browse-button" type="button" onClick={onBrowseFiles}>
              <FolderOpen size={16} aria-hidden="true" />
              Browse images
            </button>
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
            </span>
          </li>
        );
      })}
    </ul>
  );
}

function Toggle({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <label className={`check-row${disabled ? " is-disabled" : ""}`}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span className="check-indicator">
        <Check size={12} aria-hidden="true" />
      </span>
      {label}
    </label>
  );
}

function Inspector() {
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

  const chooseFolder = async () => {
    const dir = await open({ directory: true, multiple: false });
    if (typeof dir === "string") updateOutput({ dir });
  };

  return (
    <aside className="inspector-panel" aria-label="Conversion settings">
      <div className="inspector-heading">
        <div>
          <p className="eyebrow">OUTPUT</p>
          <h2>Convert to</h2>
        </div>
      </div>

      <div className="inspector-content">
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
            <div className="segmented" role="radiogroup" aria-label="Compression">
              {[
                { value: true, label: "Lossless" },
                { value: false, label: "Lossy" },
              ].map((option) => (
                <button
                  key={option.label}
                  type="button"
                  role="radio"
                  aria-checked={settings.lossless === option.value}
                  className={settings.lossless === option.value ? "is-active" : ""}
                  onClick={() => updateSettings({ lossless: option.value })}
                >
                  {option.label}
                </button>
              ))}
            </div>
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

        <UpscaleSection />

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
          </section>
        )}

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
          />
          <p className="field-hint">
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
      </div>

      <div className="inspector-footer">
        {(batchWarnings > 0 || blocked.length > 0) && (
          <p className="footer-note">
            <AlertTriangle size={14} aria-hidden="true" />
            {blocked.length > 0
              ? `${blocked.length} ${blocked.length === 1 ? "image needs" : "images need"} a different format and will be skipped.`
              : "Some images will lose detail. Select one to see what changes."}
          </p>
        )}
        <RunFooter formatName={spec?.name ?? ""} />
      </div>
    </aside>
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
      if (event.key === "Enter" && !["INPUT", "SELECT", "TEXTAREA", "BUTTON"].includes(tag) && pending.length) {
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
              <span className="run-label">{summary.join(" · ")}</span>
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
              ? `Convert ${pending.length} ${pending.length === 1 ? "image" : "images"} to ${formatName}`
              : again.length > 0
                ? `Convert all ${again.length} again to ${formatName}`
                : `Convert to ${formatName}`}
          </button>
        </motion.div>
      )}
    </AnimatePresence>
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
          <div className="segmented" role="radiogroup" aria-label="Upscale factor">
            {([2, 3, 4] as const).map((factor) => (
              <button
                key={factor}
                type="button"
                role="radio"
                aria-checked={upscale.factor === factor}
                className={upscale.factor === factor ? "is-active" : ""}
                onClick={() => change({ factor })}
              >
                {factor}×
              </button>
            ))}
          </div>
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
