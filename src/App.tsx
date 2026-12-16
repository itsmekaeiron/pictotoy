import { AnimatePresence, motion, useReducedMotion } from "motion/react";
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
  FileImage,
  FolderOpen,
  FolderPlus,
  ImagePlus,
  Info,
  Loader2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import "./App.css";
import { inDesktopApp, ipc, type FormatEntry, type Inspection, type Warning } from "./ipc";
import { useSpring } from "./motion";
import { useWorkspaceStore, type QueueItem } from "./store";
import { Hint, Titlebar, detectPlatform } from "./Titlebar";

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

function App() {
  const formats = useWorkspaceStore((s) => s.formats);
  const loadFormats = useWorkspaceStore((s) => s.loadFormats);
  const addPaths = useWorkspaceStore((s) => s.addPaths);
  const [isDragOver, setIsDragOver] = useState(false);

  useEffect(() => {
    if (inDesktopApp) void loadFormats();
  }, [loadFormats]);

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
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "o") {
        event.preventDefault();
        void (event.shiftKey ? browseFolder() : browseFiles());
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

function StatusIcon({ item }: { item: QueueItem }) {
  const blocked = item.warnings.some((w) => w.severity === "block");
  switch (item.status) {
    case "inspecting":
    case "converting":
      return <Loader2 size={14} className="spin status-busy" aria-label={item.status === "converting" ? "Converting" : "Reading"} />;
    case "done":
      return <CheckCircle2 size={14} className="status-ok" aria-label="Converted" />;
    case "failed":
    case "unreadable":
      return <CircleAlert size={14} className="status-error" aria-label="Failed" />;
    case "skipped":
      return <Ban size={14} className="status-muted" aria-label="Skipped" />;
    default:
      if (blocked) return <Ban size={14} className="status-error" aria-label="Can't convert with these settings" />;
      if (item.warnings.some((w) => w.severity === "warn"))
        return <AlertTriangle size={14} className="status-warn" aria-label="Has warnings" />;
      return null;
  }
}

function Queue({ onBrowseFiles, onBrowseFolder }: { onBrowseFiles: () => void; onBrowseFolder: () => void }) {
  const items = useWorkspaceStore((s) => s.items);
  const selectedId = useWorkspaceStore((s) => s.selectedId);
  const removeItem = useWorkspaceStore((s) => s.removeItem);
  const selectItem = useWorkspaceStore((s) => s.selectItem);
  const reduced = useReducedMotion();
  const snappy = useSpring("snappy");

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

      <div className="queue-content">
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
          <div className="queue-list" role="list" aria-label="Queued images">
            <AnimatePresence initial={false}>
              {items.map((item) => (
                <motion.div
                  key={item.id}
                  role="listitem"
                  layout={!reduced}
                  initial={reduced ? false : { opacity: 0, y: 8 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.97, height: 0 }}
                  transition={snappy}
                  className={`queue-item${selectedId === item.id ? " is-selected" : ""}`}
                >
                  <button
                    type="button"
                    className="queue-item-main"
                    onClick={() => selectItem(item.id)}
                    aria-pressed={selectedId === item.id}
                    title={item.path}
                  >
                    {item.thumbUrl ? (
                      <img className="queue-thumbnail" src={item.thumbUrl} alt="" />
                    ) : (
                      <span className="queue-thumbnail" aria-hidden="true" />
                    )}
                    <span className="queue-file-copy">
                      <span className="queue-file-name">{item.name}</span>
                      <span className="queue-file-meta">
                        {item.inspection
                          ? `${item.inspection.info.width} × ${item.inspection.info.height} · ${formatBytes(item.inspection.fileSize)}`
                          : item.status === "unreadable"
                            ? "Can't be read"
                            : "Reading…"}
                      </span>
                    </span>
                    <span className="queue-status">
                      <StatusIcon item={item} />
                    </span>
                  </button>
                  <button
                    className="queue-remove icon-button"
                    type="button"
                    onClick={() => removeItem(item.id)}
                    aria-label={`Remove ${item.name}`}
                    title="Remove from queue"
                  >
                    <X size={14} aria-hidden="true" />
                  </button>
                </motion.div>
              ))}
            </AnimatePresence>
          </div>
        )}
      </div>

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

const previewCache = new Map<string, string>();

function Canvas({ isDragOver, onBrowseFiles }: { isDragOver: boolean; onBrowseFiles: () => void }) {
  const item = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const reduced = useReducedMotion();
  const smooth = useSpring("smooth");
  const snappy = useSpring("snappy");
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const path = item?.inspection ? item.path : null;

  useEffect(() => {
    setPreviewError(null);
    if (!path) {
      setPreviewUrl(null);
      return;
    }
    const cached = previewCache.get(path);
    if (cached) {
      setPreviewUrl(cached);
      return;
    }
    setPreviewUrl(null);
    let cancelled = false;
    const edge = Math.round(2048 * Math.min(window.devicePixelRatio || 1, 2));
    ipc.preview(path, edge).then(
      (url) => {
        previewCache.set(path, url);
        if (!cancelled) setPreviewUrl(url);
      },
      (error) => !cancelled && setPreviewError(String(error?.message ?? error)),
    );
    return () => {
      cancelled = true;
    };
  }, [path]);

  const info = item?.inspection?.info;
  return (
    <section className="preview-panel" aria-label="Image preview">
      <div className="preview-toolbar">
        <div className="preview-title-wrap">
          <span className="preview-title" title={item?.path}>
            {item?.name ?? "Preview"}
          </span>
          {info && (
            <span className="preview-subtitle">
              {info.format.toUpperCase()} · {info.width} × {info.height} · {info.bitDepth}-bit
            </span>
          )}
        </div>
      </div>

      <motion.div
        className={`preview-canvas${isDragOver ? " is-drag-over" : ""}`}
        animate={isDragOver && !reduced ? { scale: 1.008 } : { scale: 1 }}
        transition={smooth}
      >
        {previewUrl ? (
          <img className="preview-image" src={previewUrl} alt={`Preview of ${item?.name}`} />
        ) : item && (item.status === "unreadable" || previewError) ? (
          <div className="canvas-empty">
            <div className="canvas-empty-mark">
              <CircleAlert size={24} aria-hidden="true" />
            </div>
            <h2>This image can't be opened</h2>
            <p>{item.error?.message ?? previewError}</p>
          </div>
        ) : item ? (
          <div className="canvas-empty" aria-live="polite">
            <Loader2 size={20} className="spin status-busy" aria-label="Loading preview" />
          </div>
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
            <p>HEIC, AVIF, JPEG, PNG, WebP and TIFF. Nothing leaves this computer.</p>
            <button className="browse-button" type="button" onClick={onBrowseFiles}>
              <FolderOpen size={16} aria-hidden="true" />
              Browse images
            </button>
          </div>
        )}
        {isDragOver && <div className="drop-overlay" aria-hidden="true" />}
      </motion.div>

      <div className="preview-caption">
        {info ? (
          <>
            <span>Decoded by {info.decoder}</span>
            <span className="caption-separator" aria-hidden="true" />
            <span>{item?.inspection?.metadata.icc ? "Color-managed from the embedded profile" : info.cicp ? "Color-managed from the CICP color description" : "No profile: shown as sRGB"}</span>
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
  const converting = useWorkspaceStore((s) => s.converting);
  const setFormat = useWorkspaceStore((s) => s.setFormat);
  const updateSettings = useWorkspaceStore((s) => s.updateSettings);
  const updateOutput = useWorkspaceStore((s) => s.updateOutput);
  const convert = useWorkspaceStore((s) => s.convert);

  const spec = formats.find((f) => f.id === settings.format);
  const writable = formats.filter((f) => f.write);
  const unwritable = formats.filter((f) => !f.write);
  const runnable = items.filter((i) => i.inspection && !i.warnings.some((w) => w.severity === "block"));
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

  // Enter converts (unless typing in a field).
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement;
      if (event.key === "Enter" && !["INPUT", "SELECT", "TEXTAREA", "BUTTON"].includes(target.tagName)) {
        if (!converting && runnable.length) void convert();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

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
              {unwritable.map((f) => (
                <option key={f.id} value={f.id} disabled>
                  {f.name} (read only)
                </option>
              ))}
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
                spec.lossless && spec.lossy ? "lossless or lossy" : spec.lossless ? "lossless" : "lossy",
              ].join(" · ")}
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
              </dd>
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
        <button className="convert-button" type="button" disabled={converting || runnable.length === 0} onClick={() => void convert()}>
          {converting ? <Loader2 size={16} className="spin" aria-hidden="true" /> : <ArrowDownToLine size={16} aria-hidden="true" />}
          {converting
            ? "Converting…"
            : `Convert ${runnable.length || ""} ${runnable.length === 1 ? "image" : "images"} to ${spec?.name ?? ""}`}
        </button>
      </div>
    </aside>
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
