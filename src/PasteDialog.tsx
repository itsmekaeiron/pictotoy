// Paste edits (Ctrl+Shift+V): which of the copied photo's edits the selected photos get.
import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { Toggle } from "./controls";
import { frameLabel, isIdentity } from "./frame";
import { lookLabel } from "./LookStudio";
import { useSpring } from "./motion";
import { retouchLabel } from "./Retouch";
import { EDIT_KINDS, selectionOf, type CopiedEdits, type EditKind } from "./selection";
import { useWorkspaceStore } from "./store";
import { readChoices, rememberChoices } from "./choices";

/** The kinds chosen last time (remembered between runs); until then, whatever the copied photo has. */
function lastChoice(): EditKind[] | null {
  const kinds = readChoices().pasteKinds;
  return Array.isArray(kinds) ? EDIT_KINDS.filter((k) => kinds.includes(k)) : null;
}

function describe(kind: EditKind, c: CopiedEdits) {
  const e = c.edits;
  if (kind === "look") return e.look && e.look.strength > 0 ? `Look: ${lookLabel(e.look)}` : "Look: none";
  if (kind === "retouch") return e.retouch ? `Skin retouch: ${retouchLabel(e.retouch).replace(/^./, (ch) => ch.toLowerCase())}` : "Skin retouch: off";
  return isIdentity(e.frame) ? "Framing: the original" : `Framing: ${frameLabel(e.frame)}`;
}

const has = (kind: EditKind, c: CopiedEdits) =>
  kind === "look" ? !!c.edits.look && c.edits.look.strength > 0 : kind === "retouch" ? !!c.edits.retouch : !isIdentity(c.edits.frame);

export function PasteDialog() {
  const open = useWorkspaceStore((s) => s.pasteOpen);
  const setOpen = useWorkspaceStore((s) => s.setPasteOpen);
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="palette-overlay" />
        <Dialog.Content className="about-position" aria-describedby="paste-description">
          {open && <PasteBody />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function PasteBody() {
  const snappy = useSpring("snappy");
  const copied = useWorkspaceStore((s) => s.copied)!;
  const targets = useWorkspaceStore.getState().items.length ? selectionOf(useWorkspaceStore.getState()).filter((i) => i.id !== copied.fromId) : [];
  const [kinds, setKinds] = useState<EditKind[]>(() => lastChoice() ?? EDIT_KINDS.filter((k) => has(k, copied)));
  const toggle = (k: EditKind, on: boolean) => setKinds((ks) => (on ? EDIT_KINDS.filter((x) => x === k || ks.includes(x)) : ks.filter((x) => x !== k)));
  const where = targets.length === 1 ? targets[0].name : `${targets.length} photos`;
  const crops = kinds.includes("frame") && !!copied.edits.frame?.crop && targets.length > 0;

  const paste = () => {
    rememberChoices({ pasteKinds: kinds });
    useWorkspaceStore.getState().pasteEdits(kinds);
  };

  return (
    <motion.form
      className="about paste-dialog"
      initial={{ opacity: 0, scale: 0.98, y: -8 }}
      animate={{ opacity: 1, scale: 1, y: 0 }}
      transition={snappy}
      onSubmit={(e) => {
        e.preventDefault();
        paste();
      }}
    >
      <header className="about-header">
        <div>
          <Dialog.Title className="about-title">Paste edits</Dialog.Title>
          <p className="about-version">From {copied.fromName}</p>
        </div>
        <Dialog.Close className="icon-button about-close" aria-label="Close" type="button">
          <X size={16} aria-hidden="true" />
        </Dialog.Close>
      </header>
      <div className="about-body">
        {targets.length === 0 ? (
          <p id="paste-description" className="about-copy">
            Select the photos to paste on first: click them with Ctrl or Shift held, or press Ctrl+A.
          </p>
        ) : (
          <>
            <p id="paste-description" className="about-copy">
              Choose what <strong>{where}</strong> {targets.length === 1 ? "gets" : "get"} as {targets.length === 1 ? "its" : "their"} own:
            </p>
            <fieldset className="paste-kinds">
              <legend className="sr-only">Edits to paste</legend>
              {EDIT_KINDS.map((k) => (
                <Toggle key={k} label={describe(k, copied)} checked={kinds.includes(k)} onChange={(on) => toggle(k, on)} />
              ))}
            </fieldset>
            {crops && (
              <p className="field-hint">
                The crop keeps its shape and is placed again on each photo, {copied.edits.frame?.anchor === "faces" ? "on the faces where there are any" : "in the middle"}.
              </p>
            )}
          </>
        )}
        <div className="paste-actions">
          <Dialog.Close className="subtle-button" type="button">
            Cancel
          </Dialog.Close>
          <button className="convert-button paste-submit" type="submit" disabled={targets.length === 0 || kinds.length === 0} autoFocus>
            Paste on {where}
          </button>
        </div>
      </div>
    </motion.form>
  );
}
