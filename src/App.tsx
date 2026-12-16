import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import * as Tooltip from "@radix-ui/react-tooltip";
import {
  ArrowDownToLine,
  Check,
  ChevronDown,
  FileImage,
  FolderOpen,
  ImagePlus,
  Info,
  Minus,
  Plus,
  SlidersHorizontal,
  Sparkles,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type DragEvent } from "react";
import "./App.css";
import { useSpring } from "./motion";
import { useWorkspaceStore } from "./store";
import { Hint, Titlebar, detectPlatform } from "./Titlebar";

const PLATFORM = detectPlatform();

const OUTPUT_FORMATS = ["JPEG", "PNG", "WebP", "AVIF", "TIFF", "Original"] as const;

function formatBytes(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function App() {
  const items = useWorkspaceStore((state) => state.items);
  const selectedId = useWorkspaceStore((state) => state.selectedId);
  const addFiles = useWorkspaceStore((state) => state.addFiles);
  const removeQueuedItem = useWorkspaceStore((state) => state.removeItem);
  const selectItem = useWorkspaceStore((state) => state.selectItem);
  const [isDragOver, setIsDragOver] = useState(false);
  const [format, setFormat] = useState<(typeof OUTPUT_FORMATS)[number]>("PNG");
  const [quality, setQuality] = useState(92);
  const [keepMetadata, setKeepMetadata] = useState(true);
  const [stripGps, setStripGps] = useState(true);
  const [upscale, setUpscale] = useState(false);
  const [previewUnavailable, setPreviewUnavailable] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const prefersReducedMotion = useReducedMotion();
  const snappy = useSpring("snappy");
  const smooth = useSpring("smooth");
  const selectedItem = items.find((item) => item.id === selectedId) ?? null;

  useEffect(() => {
    setPreviewUnavailable(false);
  }, [selectedId]);

  function handleDrop(event: DragEvent<HTMLElement>) {
    event.preventDefault();
    setIsDragOver(false);
    addFiles(Array.from(event.dataTransfer.files));
  }

  return (
    <Tooltip.Provider delayDuration={400}>
      <main
        className="app-shell"
        onDragEnter={(event) => {
          event.preventDefault();
          setIsDragOver(true);
        }}
        onDragOver={(event) => event.preventDefault()}
        onDragLeave={(event) => {
          const nextTarget = event.relatedTarget;
          if (!(nextTarget instanceof Node) || !event.currentTarget.contains(nextTarget)) setIsDragOver(false);
        }}
        onDrop={handleDrop}
      >
      <Titlebar platform={PLATFORM} />

      <section className="workspace" aria-label="Image conversion workspace">
        <aside className="queue-panel" aria-label="File queue">
          <div className="panel-heading">
            <div>
              <p className="eyebrow">WORKSPACE</p>
              <h1>Files <span className="count-badge">{items.length}</span></h1>
            </div>
            <Hint label="Add images">
              <button
                className="icon-button"
                type="button"
                onClick={() => fileInputRef.current?.click()}
                aria-label="Add images"
              >
                <Plus size={17} aria-hidden="true" />
              </button>
            </Hint>
            <input
              ref={fileInputRef}
              className="file-input"
              type="file"
              accept="image/*"
              multiple
              aria-hidden="true"
              tabIndex={-1}
              onChange={(event) => {
                if (event.currentTarget.files) addFiles(Array.from(event.currentTarget.files));
                event.currentTarget.value = "";
              }}
            />
          </div>

          <div className="queue-content">
            {items.length === 0 ? (
              <div className="queue-empty">
                <div className="empty-icon"><FileImage size={18} aria-hidden="true" /></div>
                <p className="empty-title">No images yet</p>
                <p className="empty-copy">Add images to start building your batch.</p>
                <button className="text-button" type="button" onClick={() => fileInputRef.current?.click()}>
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
                      layout={!prefersReducedMotion}
                      initial={prefersReducedMotion ? false : { opacity: 0, y: 8 }}
                      animate={{ opacity: 1, y: 0 }}
                      exit={prefersReducedMotion ? { opacity: 0 } : { opacity: 0, scale: 0.97, height: 0 }}
                      transition={snappy}
                      className={`queue-item${selectedId === item.id ? " is-selected" : ""}`}
                    >
                      <button
                        type="button"
                        className="queue-item-main"
                        onClick={() => selectItem(item.id)}
                        aria-pressed={selectedId === item.id}
                        title={item.file.name}
                      >
                        <img className="queue-thumbnail" src={item.previewUrl} alt="" />
                        <span className="queue-file-copy">
                          <span className="queue-file-name">{item.file.name}</span>
                          <span className="queue-file-meta">{formatBytes(item.file.size)}</span>
                        </span>
                      </button>
                      <button
                        className="queue-remove icon-button"
                        type="button"
                        onClick={() => removeQueuedItem(item.id)}
                        aria-label={`Remove ${item.file.name}`}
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
            <button className="subtle-button" type="button" onClick={() => fileInputRef.current?.click()}>
              <ImagePlus size={15} aria-hidden="true" />
              Add images
            </button>
            <span className="queue-footnote">Drop files anywhere</span>
          </div>
        </aside>

        <section className="preview-panel" aria-label="Image preview">
          <div className="preview-toolbar">
            <div className="preview-title-wrap">
              <span className="preview-title">{selectedItem?.file.name ?? "Preview"}</span>
              {selectedItem && <span className="preview-subtitle">{formatBytes(selectedItem.file.size)}</span>}
            </div>
            <div className="preview-tools">
              <button className="tool-button" type="button" disabled aria-label="Zoom out">
                <Minus size={15} aria-hidden="true" />
              </button>
              <span className="zoom-label">Fit</span>
              <button className="tool-button" type="button" disabled aria-label="Zoom in">
                <Plus size={15} aria-hidden="true" />
              </button>
            </div>
          </div>

          <motion.div
            className={`preview-canvas${isDragOver ? " is-drag-over" : ""}`}
            animate={isDragOver && !prefersReducedMotion ? { scale: 1.008 } : { scale: 1 }}
            transition={smooth}
          >
            {selectedItem && !previewUnavailable ? (
              <img
                className="preview-image"
                src={selectedItem.previewUrl}
                alt={`Preview of ${selectedItem.file.name}`}
                onError={() => setPreviewUnavailable(true)}
              />
            ) : (
              <div className="canvas-empty">
                <motion.div
                  className="canvas-empty-mark"
                  animate={isDragOver && !prefersReducedMotion ? { scale: 1.06 } : { scale: 1 }}
                  transition={snappy}
                >
                  {previewUnavailable ? <Info size={25} aria-hidden="true" /> : <ImagePlus size={25} aria-hidden="true" />}
                </motion.div>
                <h2>{previewUnavailable ? "Preview unavailable" : isDragOver ? "Drop images to add" : "Your canvas is ready"}</h2>
                <p>
                  {previewUnavailable
                    ? "This format is queued, but the web preview cannot decode it yet."
                    : "Drop image files here, or browse your device to get started."}
                </p>
                <button className="browse-button" type="button" onClick={() => fileInputRef.current?.click()}>
                  <FolderOpen size={16} aria-hidden="true" />
                  Browse images
                </button>
              </div>
            )}
            {isDragOver && <div className="drop-overlay" aria-hidden="true" />}
          </motion.div>

          <div className="preview-caption">
            <span>{selectedItem ? "Source image" : "No image selected"}</span>
            <span className="caption-separator" aria-hidden="true" />
            <span>Color-managed preview in a future phase</span>
          </div>
        </section>

        <aside className="inspector-panel" aria-label="Conversion settings">
          <div className="inspector-heading">
            <div>
              <p className="eyebrow">OUTPUT</p>
              <h2>Settings</h2>
            </div>
            <SlidersHorizontal size={17} aria-hidden="true" />
          </div>

          <div className="inspector-content">
            <section className="setting-section">
              <label className="field-label" htmlFor="format-select">Format</label>
              <div className="select-wrap">
                <select id="format-select" value={format} onChange={(event) => setFormat(event.target.value as typeof format)}>
                  {OUTPUT_FORMATS.map((option) => <option key={option}>{option}</option>)}
                </select>
                <ChevronDown size={15} aria-hidden="true" />
              </div>
              <p className="field-hint">Original dimensions and profile retained where supported.</p>
            </section>

            <section className="setting-section">
              <div className="setting-row">
                <label className="field-label" htmlFor="quality-range">Quality</label>
                <span className="numeric-value">{quality}<span className="unit">%</span></span>
              </div>
              <input
                id="quality-range"
                className="range-input"
                type="range"
                min="70"
                max="100"
                value={quality}
                onChange={(event) => setQuality(Number(event.target.value))}
                disabled={format === "PNG" || format === "TIFF" || format === "Original"}
              />
              <div className="range-labels"><span>Smaller file</span><span>Higher detail</span></div>
            </section>

            <section className="setting-section">
              <p className="field-label">Upscaling</p>
              <button
                className={`upscale-option${upscale ? " is-on" : ""}`}
                type="button"
                aria-pressed={upscale}
                onClick={() => setUpscale((value) => !value)}
              >
                <span className="upscale-icon"><Sparkles size={16} aria-hidden="true" /></span>
                <span className="upscale-copy">
                  <span className="upscale-title">AI upscaling</span>
                  <span className="upscale-caption">2× · Real-ESRGAN</span>
                </span>
                <span className={`switch${upscale ? " is-on" : ""}`} aria-hidden="true"><span /></span>
              </button>
              <p className="field-hint">Local model support will be added in a later phase.</p>
            </section>

            <section className="setting-section metadata-section">
              <div className="metadata-heading">
                <p className="field-label">Metadata</p>
                <Info size={14} aria-hidden="true" />
              </div>
              <label className="check-row">
                <input type="checkbox" checked={keepMetadata} onChange={(event) => setKeepMetadata(event.target.checked)} />
                <span className="check-indicator"><Check size={12} aria-hidden="true" /></span>
                Keep metadata
              </label>
              <label className={`check-row${!keepMetadata ? " is-disabled" : ""}`}>
                <input
                  type="checkbox"
                  checked={stripGps}
                  disabled={!keepMetadata}
                  onChange={(event) => setStripGps(event.target.checked)}
                />
                <span className="check-indicator"><Check size={12} aria-hidden="true" /></span>
                Strip GPS location
              </label>
            </section>
          </div>

          <div className="inspector-footer">
            <div className="phase-note">
              <Info size={15} aria-hidden="true" />
              <span>Conversion engine arrives in Phase 2.</span>
            </div>
            <button className="convert-button" type="button" disabled title="Conversion becomes available in Phase 2">
              <ArrowDownToLine size={16} aria-hidden="true" />
              Convert {items.length > 0 ? `${items.length} ${items.length === 1 ? "image" : "images"}` : "images"}
            </button>
          </div>
        </aside>
      </section>
      <div className="sr-only" aria-live="polite">
        {items.length} {items.length === 1 ? "image" : "images"} in queue
      </div>
      </main>
    </Tooltip.Provider>
  );
}

export default App;
