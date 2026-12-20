// The "?" overlay: every keyboard shortcut on one page.
import * as Dialog from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import { motion } from "motion/react";
import { create } from "zustand";
import { useSpring } from "./motion";

export const useShortcuts = create<{ open: boolean; setOpen: (open: boolean) => void }>((set) => ({
  open: false,
  setOpen: (open) => set({ open }),
}));

type Row = [keys: string[], what: string];

function groups(mod: string): { title: string; rows: Row[] }[] {
  return [
    {
      title: "Photos",
      rows: [
        [[`${mod}O`], "Add photos"],
        [[`${mod}Shift+O`], "Add a folder"],
        [[`${mod}V`], "Paste a screenshot or copied files"],
        [["↑", "↓"], "Previous or next photo"],
        [["Shift+↑", "Shift+↓"], "Select several"],
        [[`${mod}A`], "Select all"],
        [["Alt+↑", "Alt+↓"], "Move the photo up or down"],
        [["Delete"], "Remove from the list"],
        [["Esc"], "Back to one photo, or stop converting"],
      ],
    },
    {
      title: "Editing",
      rows: [
        [["C"], "Crop and turn (Frame)"],
        [[`${mod}Shift+C`], "Copy this photo's edits"],
        [[`${mod}Shift+V`], "Paste edits on the selected photos"],
        [[`${mod}Z`], "Undo"],
        [[`${mod}Shift+Z`, `${mod}Y`], "Redo"],
      ],
    },
    {
      title: "Viewing",
      rows: [
        [["Space"], "Compare with the original"],
        [[`${mod}0`], "Fit to window"],
        [[`${mod}1`], "Actual pixels"],
        [[`${mod}+`, `${mod}−`], "Zoom in or out"],
        [[`${mod}B`], "Hide or show the photo list"],
      ],
    },
    {
      title: "Everything else",
      rows: [
        [["Enter"], "Convert the photos that are ready"],
        [[`${mod}K`], "All commands"],
        [["?"], "This list"],
      ],
    },
  ];
}

export function ShortcutsDialog({ mod }: { mod: string }) {
  const open = useShortcuts((s) => s.open);
  const setOpen = useShortcuts((s) => s.setOpen);
  const snappy = useSpring("snappy");
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Portal>
        <Dialog.Overlay className="palette-overlay" />
        <Dialog.Content className="about-position" aria-describedby={undefined}>
          <motion.div className="about shortcuts" initial={{ opacity: 0, scale: 0.98, y: -8 }} animate={{ opacity: 1, scale: 1, y: 0 }} transition={snappy}>
            <header className="about-header">
              <Dialog.Title className="about-title">Keyboard shortcuts</Dialog.Title>
              <Dialog.Close className="icon-button about-close" aria-label="Close" type="button">
                <X size={16} aria-hidden="true" />
              </Dialog.Close>
            </header>
            <div className="about-body shortcuts-body">
              {groups(mod).map((g) => (
                <section key={g.title} className="shortcuts-group" aria-label={g.title}>
                  <h3 className="shortcuts-title">{g.title}</h3>
                  <dl className="shortcuts-list">
                    {g.rows.map(([keys, what]) => (
                      <div key={what} className="shortcuts-row">
                        <dt>
                          {keys.map((k, n) => (
                            <span key={k}>
                              {n > 0 && <span className="shortcuts-or"> or </span>}
                              <kbd>{k}</kbd>
                            </span>
                          ))}
                        </dt>
                        <dd>{what}</dd>
                      </div>
                    ))}
                  </dl>
                </section>
              ))}
            </div>
          </motion.div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
