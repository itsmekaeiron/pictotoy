// The Convert tab's "Watch a folder".
import { open } from "@tauri-apps/plugin-dialog";
import { Eye } from "lucide-react";
import { Toggle } from "./controls";
import { lastWatched, useWatching, watchFolder } from "./watching";

async function chooseAndWatch() {
  const folder = await open({ directory: true, multiple: false, defaultPath: lastWatched() ?? undefined, title: "Watch a folder" });
  if (typeof folder === "string") await watchFolder(folder);
}

export function WatchSection() {
  const folder = useWatching((s) => s.folder);
  const converted = useWatching((s) => s.converted);
  return (
    <section className="setting-section" aria-labelledby="watch-label">
      <p className="field-label" id="watch-label">
        Watch a folder
      </p>
      <Toggle checked={!!folder} onChange={(on) => void (on ? chooseAndWatch() : watchFolder(null))} label="Convert new photos as they arrive" />
      {folder ? (
        <>
          <p className="watch-status" aria-live="polite">
            <Eye size={14} aria-hidden="true" />
            <span className="truncate" title={folder}>
              {folder}
            </span>
          </p>
          <p className="field-hint">
            {converted === 0 ? "Waiting for new photos." : `${converted} photo${converted === 1 ? "" : "s"} added so far.`} They're converted with the
            settings above. Files Pictotoy saves there aren't picked up again.
          </p>
          <button type="button" className="text-button" onClick={() => void chooseAndWatch()}>
            Watch another folder…
          </button>
        </>
      ) : (
        <p className="field-hint">Photos copied or saved into the folder are added and converted with these settings, while Pictotoy is open.</p>
      )}
    </section>
  );
}
