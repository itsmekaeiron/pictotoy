import * as Dialog from "@radix-ui/react-dialog";
import { motion } from "motion/react";
import { BookmarkPlus, CornerDownLeft, Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { BUILT_IN_PRESETS, matchPreset } from "./presets";
import { LOOKS, SEASONS } from "./looks";
import { useSpring } from "./motion";
import { entryTitle } from "./history";
import { editsInView, hasOwn, hasPhotoEdits, isActive, isPending, isRunnable, useWorkspaceStore, type QueueItem } from "./store";
import { selectionOf } from "./selection";
import type { ConvertSettings, UpscaleSettings } from "./ipc";
import { viewerControls } from "./viewer/controls";
import { useInspectorTab } from "./inspector";
import { RETOUCH_STYLES } from "./Retouch";
import { useShortcuts } from "./ShortcutsDialog";
import { useLayout } from "./layout";
import { INSPECTOR_WIDTH } from "./choices";
import { GOALS } from "./goals";

export type Command = {
  id: string;
  group: string;
  label: string;
  /** Extra words that should find this command. */
  keywords?: string;
  shortcut?: string;
  run: () => void;
};

/** The file on disk behind a queued path (one page of a document is `file.pdf#page=3`). */
export function filePath(path: string) {
  return path.replace(/#page=\d+$/, "");
}

export function revealFile(path: string) {
  void revealItemInDir(filePath(path)).catch(() =>
    useWorkspaceStore.getState().notify("The folder couldn't be opened."),
  );
}

export function copyText(text: string, what: string) {
  void navigator.clipboard.writeText(text).then(
    () => useWorkspaceStore.getState().notify(`${what} copied.`),
    () => useWorkspaceStore.getState().notify(`The ${what.toLowerCase()} couldn't be copied.`),
  );
}

/** What can be retried: failed or cancelled items that could be read. */
export const isRetryable = (item: QueueItem) => (item.status === "failed" || item.status === "cancelled") && !!item.inspection;

type Actions = { browseFiles: () => void; browseFolder: () => void; chooseOutputFolder: () => void; mod: string };

/** Every command that applies right now. */
function useCommands({ browseFiles, browseFolder, chooseOutputFolder, mod }: Actions): Command[] {
  const s = useWorkspaceStore();
  return useMemo(() => {
    const list: Command[] = [];
    const add = (group: string, id: string, label: string, run: () => void, extra: Partial<Command> = {}) =>
      list.push({ id, group, label, run, ...extra });
    const selected = s.items.find((i) => i.id === s.selectedId) ?? null;
    const pending = s.items.filter(isPending);
    const runnable = s.items.filter(isRunnable);
    const running = s.items.some(isActive);
    const retryable = s.items.filter(isRetryable);
    const spec = s.formats.find((f) => f.id === s.settings.format);
    const settings = s.settings;
    const set = (patch: Partial<ConvertSettings>) => s.updateSettings(patch);

    add("Files", "add-images", "Add images…", browseFiles, { shortcut: `${mod}O`, keywords: "open browse import" });
    add("Files", "add-folder", "Add folder…", browseFolder, { shortcut: `${mod}Shift+O`, keywords: "open directory import" });
    add("Files", "paste", "Paste from clipboard", () => void s.paste(), { shortcut: `${mod}V`, keywords: "screenshot copy" });
    if (selected) {
      add("Files", "remove", `Remove ${selected.name}`, () => s.removeItem(selected.id), { shortcut: "Delete", keywords: "delete" });
      add("Files", "reveal", "Show original in folder", () => revealFile(selected.path), { keywords: "explorer finder reveal" });
      if (selected.report?.output) {
        const output = selected.report.output;
        add("Files", "reveal-output", "Show converted file in folder", () => revealFile(output), { keywords: "explorer finder reveal result" });
      }
    }
    if (s.items.length > 0) add("Files", "clear", "Clear queue", s.clearQueue, { keywords: "remove all empty" });
    const sel = selectionOf(s);
    if (s.items.length > 1 && sel.length < s.items.length) add("Files", "select-all", "Select all photos", s.selectAll, { shortcut: `${mod}A`, keywords: "multiple several every" });
    if (sel.length > 1) {
      const ids = sel.map((i) => i.id);
      add("Files", "remove-selected", `Remove the ${sel.length} selected photos`, () => s.removeItems(ids), { keywords: "delete multiple" });
      add("Convert", "convert-selected", `Convert the ${sel.length} selected photos`, () => void s.retry(ids), { keywords: "start run save multiple" });
      add("Edit", "reset-selected", `Reset the ${sel.length} selected photos`, () => s.resetPhotos(ids), { keywords: "revert original default undo edits multiple" });
    }
    if (selected) add("Edit", "copy-edits", `Copy the edits of ${selected.name}`, () => s.copyEdits(), { shortcut: `${mod}Shift+C`, keywords: "look retouch crop frame settings apply same" });
    if (s.copied && sel.some((i) => i.id !== s.copied!.fromId))
      add("Edit", "paste-edits", `Paste edits from ${s.copied.fromName}…`, () => s.setPasteOpen(true), { shortcut: `${mod}Shift+V`, keywords: "look retouch crop frame settings apply same" });
    const lastDone = s.past[s.past.length - 1];
    const lastUndone = s.future[s.future.length - 1];
    if (lastDone) add("Edit", "undo", `Undo ${entryTitle(lastDone)}`, s.undo, { shortcut: `${mod}Z`, keywords: "history back revert" });
    if (lastUndone) add("Edit", "redo", `Redo ${entryTitle(lastUndone)}`, s.redo, { shortcut: `${mod}Shift+Z`, keywords: "history again" });
    if (selected && hasPhotoEdits(selected))
      add("Edit", "reset-photo", `Reset ${selected.name}`, () => s.resetPhoto(selected.id), { keywords: "reset this photo revert original default undo edits" });

    if (pending.length > 0)
      add("Convert", "convert", `Convert ${pending.length} ${pending.length === 1 ? "image" : "images"}`, () => void s.convert(), {
        shortcut: "Enter",
        keywords: "start run save",
      });
    else if (runnable.length > 0 && !running)
      add("Convert", "convert-again", `Convert all ${runnable.length} again`, () => void s.convert(true), { keywords: "start run save" });
    if (retryable.length > 0) add("Convert", "retry", `Retry ${retryable.length} failed`, () => void s.retry(retryable.map((i) => i.id)));
    if (running) {
      if (s.paused) add("Convert", "resume", "Resume conversion", s.resume, { keywords: "continue play" });
      else add("Convert", "pause", "Pause conversion", s.pause);
      add("Convert", "cancel", "Cancel conversion", s.cancelAll, { shortcut: "Esc", keywords: "stop" });
    }

    if (selected?.inspection) {
      add("View", "compare", s.compare ? "Hide comparison" : "Compare with the result", () => s.setCompare((c) => !c), {
        shortcut: "Space",
        keywords: "before after split preview",
      });
      add("View", "fit", "Fit to window", () => viewerControls.current?.fit(), { shortcut: `${mod}0`, keywords: "zoom" });
      add("View", "actual", "Actual pixels (100%)", () => viewerControls.current?.actualSize(), { shortcut: `${mod}1`, keywords: "zoom" });
      add("View", "zoom-in", "Zoom in", () => viewerControls.current?.zoomBy(2), { shortcut: `${mod}+` });
      add("View", "zoom-out", "Zoom out", () => viewerControls.current?.zoomBy(0.5), { shortcut: `${mod}−` });
    }
    const tabs = useInspectorTab.getState();
    if (tabs.tab !== "convert") add("View", "tab-convert", "Show conversion settings", () => tabs.setTab("convert"), { keywords: "format quality size upscale output tab" });
    if (tabs.tab !== "frame") add("View", "tab-frame", "Crop, turn or straighten", () => tabs.setTab("frame"), { keywords: "crop rotate turn flip mirror straighten aspect ratio square reframe tab", shortcut: "C" });
    if (tabs.tab !== "look") add("View", "tab-look", "Show looks and adjustments", () => tabs.setTab("look"), { keywords: "filter color grade edit adjust tab" });
    if (tabs.tab !== "retouch") add("View", "tab-retouch", "Show skin retouch", () => tabs.setTab("retouch"), { keywords: "face skin portrait people smooth beauty tab" });
    if (tabs.tab !== "details") add("View", "tab-details", "Show image details", () => tabs.setTab("details"), { keywords: "info warnings metadata tab" });
    if (s.items.length > 1) {
      add("View", "next", "Next image", () => s.selectAdjacent(1), { shortcut: "↓" });
      add("View", "previous", "Previous image", () => s.selectAdjacent(-1), { shortcut: "↑" });
    }

    const presets = [...BUILT_IN_PRESETS, ...s.customPresets];
    const active = matchPreset(presets, s.formats, settings);
    for (const p of presets) {
      if (p.id === active?.id) continue;
      add("Presets", `preset-${p.id}`, `Use preset: ${p.name}`, () => s.applySettings(p.settings(s.formats)), {
        keywords: p.custom ? "custom my saved yours" : p.description,
      });
    }
    // Saving asks for a name in the palette itself (see SAVE_PRESET).
    add("Presets", SAVE_PRESET, "Save current settings as a preset…", () => {}, { keywords: "custom new store" });
    for (const p of s.customPresets) {
      add("Presets", `delete-${p.id}`, `Delete preset: ${p.name}`, () => s.deletePreset(p.id), { keywords: "remove custom" });
    }

    for (const f of s.formats.filter((f) => f.write && f.id !== settings.format)) {
      add("Format", `format-${f.id}`, `Convert to ${f.name}`, () => s.setFormat(f.id), { keywords: `format ${f.extensions.join(" ")}` });
    }

    if (spec?.lossless && spec.lossy)
      add("Settings", "lossless", settings.lossless ? "Use lossy compression" : "Use lossless compression", () => set({ lossless: !settings.lossless }), {
        keywords: "quality compression",
      });
    add("Settings", "metadata", settings.keepMetadata ? "Remove EXIF and XMP" : "Keep EXIF and XMP", () => set({ keepMetadata: !settings.keepMetadata }), {
      keywords: "metadata privacy",
    });
    if (settings.keepMetadata)
      add("Settings", "gps", settings.stripGps ? "Keep GPS location" : "Remove GPS location", () => set({ stripGps: !settings.stripGps }), {
        keywords: "privacy location metadata",
      });
    add("Settings", "verify", settings.verify ? "Don't verify output" : "Verify output after saving", () => set({ verify: !settings.verify }));
    const setEdit = s.setEdit;
    const inView = editsInView(s);
    if (selected?.inspection) {
      for (const key of ["look", "retouch"] as const) {
        const noun = key === "look" ? "look" : "skin retouch";
        if (hasOwn(selected, key)) {
          add("Looks", `own-${key}-off`, `Use the default ${noun} for ${selected.name}`, () => s.setOwn(selected.id, key, false), {
            keywords: "per photo this photo all photos default",
          });
          add("Looks", `own-${key}-all`, `Use ${selected.name}'s ${noun} for all photos`, () => s.useForAll(selected.id, key), {
            keywords: "per photo default every",
          });
        } else {
          add("Looks", `own-${key}`, `Give ${selected.name} its own ${noun}`, () => {
            s.setOwn(selected.id, key, true);
            useInspectorTab.getState().setTab(key);
          }, { keywords: "per photo this photo only separate different" });
        }
      }
    }
    if (inView.look) add("Looks", "look-off", "Remove the look", () => setEdit({ look: null }), { keywords: "filter color grade none original season" });
    if (inView.retouch) add("Retouch", "retouch-off", "Turn off skin retouch", () => setEdit({ retouch: null }), { keywords: "face skin portrait" });
    for (const st of RETOUCH_STYLES) {
      add("Retouch", `retouch-${st.id}`, `Retouch skin: ${st.label}`, () => {
        setEdit({ retouch: st.settings });
        useInspectorTab.getState().setTab("retouch");
      }, { keywords: `face skin portrait smooth glow glass beauty people ${st.hint}` });
    }
    for (const l of LOOKS) {
      if (inView.look?.id === l.id) continue;
      const season = SEASONS.find((x) => x.id === l.season)!;
      add("Looks", `look-${l.id}`, `Look: ${l.name} ${l.kanji} (${l.meaning})`, () => {
        setEdit({ look: { id: l.id, strength: inView.look?.strength || 100, recipe: null } });
        useInspectorTab.getState().setTab("look");
      }, {
        keywords: `filter color grade season japan ${season.name} ${season.kanji} ${l.description}`,
      });
    }
    const model = s.upscaler?.available ? "photo" : "lanczos";
    const upscaleTo = (factor: UpscaleSettings["factor"]) => () =>
      set({ upscale: { factor, model: settings.upscale?.model ?? model, denoise: settings.upscale?.denoise ?? 100 } });
    if (settings.upscale) add("Settings", "upscale-off", "Don't upscale", () => set({ upscale: null }), { keywords: "upscale size" });
    for (const factor of [2, 3, 4] as const)
      if (settings.upscale?.factor !== factor)
        add("Settings", `upscale-${factor}`, `Upscale ${factor}×`, upscaleTo(factor), { keywords: "upscale ai enlarge super resolution size" });
    if (settings.maxEdge !== null) add("Settings", "size-off", "Keep the original size", () => set({ maxEdge: null }), { keywords: "resize size" });
    for (const edge of [1080, 2048, 3840])
      if (settings.maxEdge !== edge)
        add("Settings", `size-${edge}`, `Limit size to ${edge} px`, () => set({ maxEdge: edge }), { keywords: "resize shrink downscale long edge" });
    add("Help", "shortcuts", "Keyboard shortcuts", () => useShortcuts.getState().setOpen(true), { keywords: "keys hotkeys help ?", shortcut: "?" });
    {
      const layout = useLayout.getState();
      add("View", "queue-toggle", layout.queueCollapsed ? "Show the photo list" : "Hide the photo list", () => layout.set({ queueCollapsed: !layout.queueCollapsed }), {
        keywords: "queue sidebar panel collapse",
        shortcut: `${mod}B`,
      });
      add("View", "inspector-width", "Reset the settings panel width", () => layout.set({ inspectorWidth: INSPECTOR_WIDTH.initial }), { keywords: "inspector size narrow wide" });
    }
    for (const goal of GOALS)
      add("Goal", `goal-${goal.id}`, `Goal: ${goal.title}`, () => {
        s.pickGoal(goal.id);
        useLayout.getState().set({ goalPicked: true });
      }, { keywords: `preset making ${goal.line}` });
    add("Help", "about", "About Pictotoy", () => s.setAboutOpen(true), { keywords: "version info" });
    add("Help", "licenses", "Third-party licenses", () => s.setAboutOpen(true), { keywords: "open source notices credits legal" });
    add("Help", "update", "Check for updates", () => void s.checkForUpdate(), { keywords: "new version upgrade" });
    add("Settings", "output-folder", "Choose output folder…", chooseOutputFolder, { keywords: "save destination" });
    if (s.output.dir) add("Settings", "output-next", "Save next to the originals", () => s.updateOutput({ dir: null }), { keywords: "save destination" });
    return list;
  }, [s, browseFiles, browseFolder, chooseOutputFolder, mod]);
}

const SAVE_PRESET = "save-preset";

/** How well a command matches the typed words: 0 = not at all; label matches rank above keyword matches. */
function score(command: Command, words: string[]) {
  if (words.length === 0) return 1;
  const label = command.label.toLowerCase();
  const text = `${label} ${command.group} ${command.keywords ?? ""}`.toLowerCase();
  if (!words.every((w) => text.includes(w))) return 0;
  const labelWords = label.split(/[^\p{L}\p{N}]+/u);
  const inLabel = words.filter((w) => label.includes(w)).length;
  const starts = words.filter((w) => labelWords.some((lw) => lw.startsWith(w))).length;
  return 1 + inLabel * 2 + starts;
}

/** The commands to show, best first: groups ordered by their best match, commands within a group too. */
function rank(commands: Command[], words: string[]) {
  const scored = commands.map((command, i) => ({ command, i, score: score(command, words) })).filter((c) => c.score > 0);
  const best = new Map<string, number>();
  for (const c of scored) best.set(c.command.group, Math.max(best.get(c.command.group) ?? 0, c.score));
  const groups = [...best.keys()];
  return scored
    .sort(
      (a, b) =>
        best.get(b.command.group)! - best.get(a.command.group)! ||
        groups.indexOf(a.command.group) - groups.indexOf(b.command.group) ||
        b.score - a.score ||
        a.i - b.i,
    )
    .map((c) => c.command);
}

export function CommandPalette(actions: Actions) {
  const open = useWorkspaceStore((s) => s.paletteOpen);
  const setOpen = useWorkspaceStore((s) => s.setPaletteOpen);
  // Naming a new preset; Esc then goes back to the commands instead of closing.
  const [naming, setNaming] = useState(false);
  useEffect(() => {
    if (open) setNaming(false);
  }, [open]);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="palette-overlay" />
        <Dialog.Content
          className="palette-position"
          aria-describedby={undefined}
          onEscapeKeyDown={(event) => {
            if (naming) {
              event.preventDefault();
              setNaming(false);
            }
          }}
        >
          {open && <PaletteBody {...actions} naming={naming} setNaming={setNaming} onClose={() => setOpen(false)} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function PaletteBody({
  onClose,
  naming,
  setNaming,
  ...actions
}: Actions & { onClose: () => void; naming: boolean; setNaming: (naming: boolean) => void }) {
  const commands = useCommands(actions);
  const savePreset = useWorkspaceStore((s) => s.savePreset);
  const notify = useWorkspaceStore((s) => s.notify);
  const snappy = useSpring("snappy");
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const list = useRef<HTMLUListElement>(null);

  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = naming ? [] : rank(commands, words);
  const index = Math.min(active, shown.length - 1);
  const current = shown[index];

  useEffect(() => setActive(0), [query]);
  useEffect(() => setQuery(""), [naming]);
  useEffect(() => {
    list.current?.querySelector(`[data-index="${index}"]`)?.scrollIntoView({ block: "nearest" });
  }, [index]);

  const run = (command: Command | undefined) => {
    if (!command) return;
    if (command.id === SAVE_PRESET) {
      setNaming(true);
      return;
    }
    onClose();
    command.run();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (naming) {
      if (event.key === "Enter" && query.trim()) {
        event.preventDefault();
        savePreset(query.trim());
        notify(`Saved the preset “${query.trim()}”.`);
        onClose();
      }
      return;
    }
    const step = (delta: number) => {
      event.preventDefault();
      if (shown.length) setActive((index + delta + shown.length) % shown.length);
    };
    if (event.key === "ArrowDown") step(1);
    else if (event.key === "ArrowUp") step(-1);
    else if (event.key === "PageDown") step(8);
    else if (event.key === "PageUp") step(-8);
    else if (event.key === "Home" && event.ctrlKey) {
      event.preventDefault();
      setActive(0);
    } else if (event.key === "Enter") {
      event.preventDefault();
      run(current);
    }
  };

  return (
    <motion.div className="palette" initial={{ opacity: 0, scale: 0.98, y: -8 }} animate={{ opacity: 1, scale: 1, y: 0 }} transition={snappy}>
      <Dialog.Title className="sr-only">Command palette</Dialog.Title>
      <div className="palette-search">
        {naming ? <BookmarkPlus size={16} aria-hidden="true" /> : <Search size={16} aria-hidden="true" />}
        <input
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={naming ? "Name the preset and press Enter" : "Type a command, format or preset"}
          aria-label={naming ? "Preset name" : "Search commands"}
          role={naming ? undefined : "combobox"}
          aria-expanded={naming ? undefined : true}
          aria-controls={naming ? undefined : "palette-list"}
          aria-autocomplete={naming ? undefined : "list"}
          aria-activedescendant={current ? `palette-${current.id}` : undefined}
          spellCheck={false}
          maxLength={60}
        />
      </div>
      {!naming && (
        <ul className="palette-list" id="palette-list" role="listbox" aria-label="Commands" ref={list}>
          {shown.length === 0 && (
            <li className="palette-empty" role="presentation">
              No command matches “{query}”.
            </li>
          )}
          {shown.map((c, i) => (
            <PaletteRow
              key={c.id}
              command={c}
              index={i}
              active={i === index}
              heading={i === 0 || shown[i - 1].group !== c.group ? c.group : null}
              onHover={() => setActive(i)}
              onRun={() => run(c)}
            />
          ))}
        </ul>
      )}
      <p className="palette-footer" aria-hidden="true">
        {naming ? (
          <>
            <kbd>Enter</kbd> save · <kbd>Esc</kbd> back
          </>
        ) : (
          <>
            <kbd>↑</kbd>
            <kbd>↓</kbd> move · <kbd>Enter</kbd> run · <kbd>Esc</kbd> close
          </>
        )}
      </p>
    </motion.div>
  );
}

function PaletteRow({
  command,
  index,
  active,
  heading,
  onHover,
  onRun,
}: {
  command: Command;
  index: number;
  active: boolean;
  heading: string | null;
  onHover: () => void;
  onRun: () => void;
}) {
  return (
    <>
      {heading && (
        <li className="palette-group" role="presentation">
          {heading}
        </li>
      )}
      <li
        id={`palette-${command.id}`}
        data-index={index}
        role="option"
        aria-selected={active}
        className={`palette-item${active ? " is-active" : ""}`}
        // Only real pointer movement: the list changing under a still pointer mustn't move the choice.
        onPointerMove={(e) => (e.movementX || e.movementY) && onHover()}
        onClick={onRun}
      >
        <span className="palette-label">{command.label}</span>
        {active && <CornerDownLeft size={13} className="palette-enter" aria-hidden="true" />}
        {command.shortcut && <kbd className="palette-shortcut">{command.shortcut}</kbd>}
      </li>
    </>
  );
}
