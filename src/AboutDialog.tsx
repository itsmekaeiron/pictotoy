import * as Dialog from "@radix-ui/react-dialog";
import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { motion } from "motion/react";
import { Check, ChevronRight, Coffee, ExternalLink, Loader2, Search, X } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import appIcon from "./assets/app-icon.png";
import { useSpring } from "./motion";
import { useWorkspaceStore } from "./store";

type Component = {
  name: string;
  version: string;
  license: string;
  kind: string;
  url?: string;
  note?: string;
  sources?: { label: string; url: string }[];
  texts: number[];
};
type Licenses = { target: string; components: Component[]; texts: string[] };

export function AboutDialog() {
  const open = useWorkspaceStore((s) => s.aboutOpen);
  const setOpen = useWorkspaceStore((s) => s.setAboutOpen);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="palette-overlay" />
        <Dialog.Content className="about-position" aria-describedby="about-description">
          {open && <AboutBody />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function AboutBody() {
  const snappy = useSpring("snappy");
  const [version, setVersion] = useState("");
  useEffect(() => {
    void getVersion().then(setVersion, () => {});
  }, []);

  return (
    <motion.div className="about" initial={{ opacity: 0, scale: 0.98, y: -8 }} animate={{ opacity: 1, scale: 1, y: 0 }} transition={snappy}>
      <header className="about-header">
        <img src={appIcon} alt="" className="about-icon" />
        <div>
          <Dialog.Title className="about-title">Pictotoy</Dialog.Title>
          <p className="about-version">Version {version || "…"}</p>
        </div>
        <Dialog.Close className="icon-button about-close" aria-label="Close">
          <X size={16} aria-hidden="true" />
        </Dialog.Close>
      </header>
      <div className="about-body">
        <p id="about-description" className="about-copy">
          An offline image converter and AI upscaler. Your images are read and written on this computer and never uploaded.
        </p>
        <p className="field-hint">Free and open source under the MIT License. Copyright © 2026 Kaei.</p>
        <button type="button" className="text-button" onClick={() => void openUrl("https://buymeacoffee.com/kaei")}>
          <Coffee size={14} aria-hidden="true" />
          Buy me a coffee
          <ExternalLink size={13} aria-hidden="true" />
        </button>
        <UpdateSection />
        <LicenseSection />
      </div>
    </motion.div>
  );
}

function UpdateSection() {
  const auto = useWorkspaceStore((s) => s.autoUpdateCheck);
  const setAuto = useWorkspaceStore((s) => s.setAutoUpdateCheck);
  const update = useWorkspaceStore((s) => s.update);
  const check = useWorkspaceStore((s) => s.checkForUpdate);
  const checked = update.checkedAt ? new Date(update.checkedAt).toLocaleString() : null;

  return (
    <section className="about-section" aria-labelledby="updates-heading">
      <h3 id="updates-heading" className="field-label">
        Updates
      </h3>
      <label className="check-row">
        <input type="checkbox" checked={auto} onChange={(e) => setAuto(e.target.checked)} aria-describedby="updates-hint" />
        <span className="check-indicator">
          <Check size={12} aria-hidden="true" />
        </span>
        Check for updates once a day
      </label>
      <p className="field-hint" id="updates-hint">
        Off unless you turn it on. This is the only time Pictotoy uses the network: it asks GitHub for the latest version
        number. Nothing about you or your images is sent, and nothing is installed without you.
      </p>
      <div className="about-update-row">
        <button type="button" className="text-button" onClick={() => void check()} disabled={update.checking}>
          {update.checking && <Loader2 size={14} className="spin" aria-hidden="true" />}
          Check now
        </button>
        <span className="field-hint" aria-live="polite">
          {update.checking
            ? "Checking…"
            : update.error
              ? update.error
              : update.info?.newer
                ? `Version ${update.info.latest} is available.`
                : update.info
                  ? "You have the latest version."
                  : checked
                    ? `Last checked ${checked}.`
                    : "Never checked."}
        </span>
        {update.info?.newer && (
          <button type="button" className="text-button" onClick={() => void openUrl(update.info!.url)}>
            Download
            <ExternalLink size={13} aria-hidden="true" />
          </button>
        )}
      </div>
    </section>
  );
}

function LicenseSection() {
  const [data, setData] = useState<Licenses | null>(null);
  const [failed, setFailed] = useState(false);
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);

  useEffect(() => {
    // About 1 MB of license texts: loaded only when this screen opens.
    import("./generated/licenses.json").then(
      (m) => setData(m.default as Licenses),
      () => setFailed(true),
    );
  }, []);

  const shown = useMemo(() => {
    if (!data) return [];
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    return data.components.filter((c) => {
      const text = `${c.name} ${c.license} ${c.kind}`.toLowerCase();
      return words.every((w) => text.includes(w));
    });
  }, [data, query]);

  return (
    <section className="about-section" aria-labelledby="licenses-heading">
      <h3 id="licenses-heading" className="field-label">
        Third-party software
      </h3>
      <p className="field-hint">
        Pictotoy is built on open-source software. Each component is listed with its license; open one to read the full
        text. The same notices are installed with the app in THIRD_PARTY_NOTICES.txt.
      </p>
      <div className="about-search">
        <Search size={14} aria-hidden="true" />
        <input
          className="text-input"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search by name or license"
          aria-label="Search third-party software"
          aria-controls="license-list"
          spellCheck={false}
        />
      </div>
      {failed ? (
        <p className="field-hint">The license list couldn't be loaded. See THIRD_PARTY_NOTICES.txt in the app's folder.</p>
      ) : !data ? (
        <p className="field-hint">
          <Loader2 size={14} className="spin" aria-hidden="true" /> Loading…
        </p>
      ) : (
        <>
          <p className="field-hint" aria-live="polite">
            {shown.length === data.components.length ? `${shown.length} components` : `${shown.length} of ${data.components.length} components`}
          </p>
          <ul className="license-list" id="license-list">
            {shown.map((c) => {
              const id = `${c.kind}|${c.name}|${c.version}`;
              const open = expanded === id;
              return (
                <li key={id} className="license-item">
                  <button
                    type="button"
                    className="license-row"
                    aria-expanded={open}
                    onClick={() => setExpanded(open ? null : id)}
                  >
                    <ChevronRight size={14} className={`license-chevron${open ? " is-open" : ""}`} aria-hidden="true" />
                    <span className="license-name">
                      {c.name} <span className="muted">{c.version}</span>
                    </span>
                    <span className="license-kind">{c.kind}</span>
                    <span className="license-id">{c.license}</span>
                  </button>
                  {open && (
                    <div className="license-detail">
                      {c.note && <p className="field-hint">{c.note}</p>}
                      {c.url && (
                        <button type="button" className="text-button" onClick={() => void openUrl(c.url!.replace(/^git:\/\//, "https://"))}>
                          {c.url}
                          <ExternalLink size={13} aria-hidden="true" />
                        </button>
                      )}
                      {c.sources && (
                        <div className="license-sources">
                          <p className="field-hint">Complete source code (upstream release plus build patches):</p>
                          {c.sources.map((s) => (
                            <button key={s.url} type="button" className="text-button" onClick={() => void openUrl(s.url)}>
                              {s.label}
                              <ExternalLink size={13} aria-hidden="true" />
                            </button>
                          ))}
                        </div>
                      )}
                      {c.texts.map((t) => (
                        <pre key={t} className="license-text" tabIndex={0} aria-label={`License text for ${c.name}`}>
                          {data.texts[t]}
                        </pre>
                      ))}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </>
      )}
    </section>
  );
}
