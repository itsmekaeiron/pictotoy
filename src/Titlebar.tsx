import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import * as Tooltip from "@radix-ui/react-tooltip";
import { Command, Copy, Info, Keyboard, Minus, ShieldCheck, Square, X } from "lucide-react";
import { useEffect, useState, type ReactElement } from "react";
import { useWorkspaceStore } from "./store";
import { useShortcuts } from "./ShortcutsDialog";

export type Platform = "macos" | "windows" | "linux";

export function detectPlatform(): Platform {
  const ua = navigator.userAgent;
  if (/Mac/i.test(ua)) return "macos";
  if (/Windows/i.test(ua)) return "windows";
  return "linux";
}

export function Hint({ label, children }: { label: string; children: ReactElement }) {
  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content className="tooltip-content" sideOffset={6}>
          {label}
          <Tooltip.Arrow className="tooltip-arrow" />
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}

/**
 * Custom titlebar. On macOS the native traffic lights float over it (overlay titlebar style);
 * on Windows and Linux the window is undecorated and we draw caption buttons that match the
 * Windows layout (minimize, maximize/restore, close at the far right).
 */
export function Titlebar({ platform }: { platform: Platform }) {
  const inTauri = isTauri();
  const drawCaptionButtons = inTauri && platform !== "macos";

  return (
    <header className="titlebar" data-platform={platform}>
      <div className="titlebar-drag" data-tauri-drag-region>
        <div className="brand-lockup" data-tauri-drag-region>
          <TotoyMark className="brand-mark" />
          <span className="brand-name" data-tauri-drag-region>Pictotoy</span>
        </div>
      </div>
      <div className="titlebar-actions">
        <span className="offline-indicator">
          <ShieldCheck size={14} aria-hidden="true" />
          Offline
        </span>
        <Hint label="Keyboard shortcuts (?)">
          <button
            className="icon-button"
            type="button"
            aria-label="Keyboard shortcuts"
            aria-keyshortcuts="Shift+?"
            onClick={() => useShortcuts.getState().setOpen(true)}
          >
            <Keyboard size={16} aria-hidden="true" />
          </button>
        </Hint>
        <Hint label="About Pictotoy, updates and licenses">
          <button
            className="icon-button"
            type="button"
            aria-label="About Pictotoy, updates and licenses"
            onClick={() => useWorkspaceStore.getState().setAboutOpen(true)}
          >
            <Info size={16} aria-hidden="true" />
          </button>
        </Hint>
        <Hint label={`All commands (${platform === "macos" ? "⌘" : "Ctrl+"}K)`}>
          <button
            className="icon-button"
            type="button"
            aria-label="Show all commands"
            aria-keyshortcuts={platform === "macos" ? "Meta+K" : "Control+K"}
            onClick={() => useWorkspaceStore.getState().setPaletteOpen(true)}
          >
            <Command size={16} aria-hidden="true" />
          </button>
        </Hint>
      </div>
      {drawCaptionButtons && <CaptionButtons />}
    </header>
  );
}

function CaptionButtons() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    const win = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    const sync = () => win.isMaximized().then((value) => !cancelled && setMaximized(value));
    sync();
    win.onResized(sync).then((fn) => (cancelled ? fn() : (unlisten = fn)));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  const win = getCurrentWindow();
  return (
    <div className="caption-buttons">
      <button className="caption-button" type="button" aria-label="Minimize" onClick={() => win.minimize()}>
        <Minus size={16} strokeWidth={1.5} aria-hidden="true" />
      </button>
      <button
        className="caption-button"
        type="button"
        aria-label={maximized ? "Restore" : "Maximize"}
        onClick={() => win.toggleMaximize()}
      >
        {maximized ? (
          <Copy size={13} strokeWidth={1.5} aria-hidden="true" style={{ transform: "scaleX(-1)" }} />
        ) : (
          <Square size={12} strokeWidth={1.5} aria-hidden="true" />
        )}
      </button>
      <button className="caption-button is-close" type="button" aria-label="Close" onClick={() => win.close()}>
        <X size={16} strokeWidth={1.5} aria-hidden="true" />
      </button>
    </div>
  );
}

/** The Totoy, Pictotoy's mark: a picture tile with a kid's bowl cut and a one-tooth grin. */
export function TotoyMark({ className, size = 20 }: { className?: string; size?: number }) {
  return (
    <svg className={className} viewBox="19 26 87 87" width={size} height={size} aria-hidden="true">
      <g transform="rotate(-8 62 66)">
        <path d="M50 34H74A24 24 0 0 1 98 58V82A24 24 0 0 1 74 106H50A24 24 0 0 1 26 82V58A24 24 0 0 1 50 34Z" fill="#F5EEE3" stroke="#F5EEE3" strokeWidth="5" strokeLinejoin="round" />
        <path d="M50 34H74A24 24 0 0 1 98 58V82A24 24 0 0 1 74 106H50A24 24 0 0 1 26 82V58A24 24 0 0 1 50 34Z" fill="#F26A21" />
        <path d="M26 60V58A24 24 0 0 1 50 34H74A24 24 0 0 1 98 58V60H75L72.5 64L70 60Z" fill="#1C1A17" />
        <path d="M44 72H80C80 82 72 89 62 89C52 89 44 82 44 72Z" fill="#1C1A17" />
        <path d="M64 72H71V77Q71 78.5 69.5 78.5H65.5Q64 78.5 64 77Z" fill="#F5EEE3" />
      </g>
    </svg>
  );
}
