// Whether the look (or retouch) being edited is every photo's default or the selected photo's own.
import { Segmented } from "./controls";
import { frameLabel, type FrameSettings } from "./frame";
import { lookLabel } from "./LookStudio";
import { retouchLabel } from "./Retouch";
import { selectionCount } from "./selection";
import { hasOwn, useWorkspaceStore, type EditKey } from "./store";

const NOUN: Record<EditKey, string> = { look: "look", retouch: "retouch", frame: "framing" };

export function EditScope({ kind }: { kind: EditKey }) {
  const selected = useWorkspaceStore((s) => s.items.find((i) => i.id === s.selectedId) ?? null);
  const fallback = useWorkspaceStore((s) => s.settings[kind]);
  const others = useWorkspaceStore((s) => s.items.filter((i) => i.id !== s.selectedId && hasOwn(i, kind)).length);
  const setOwn = useWorkspaceStore((s) => s.setOwn);
  const useForAll = useWorkspaceStore((s) => s.useForAll);
  const notify = useWorkspaceStore((s) => s.notify);
  // With several photos selected, "This photo" is all of them.
  const count = useWorkspaceStore(selectionCount);
  const many = count > 1;
  const noun = NOUN[kind];
  const own = hasOwn(selected, kind);
  const describe = (v: typeof fallback) =>
    kind === "frame"
      ? frameLabel(v as FrameSettings | null)
      : kind === "look"
      ? v
        ? `the ${lookLabel(v as Parameters<typeof lookLabel>[0])} look`
        : "no look"
      : v
        ? retouchLabel(v as Parameters<typeof retouchLabel>[0]).replace(/^./, (c) => c.toLowerCase())
        : "no retouch";

  if (!selected) return null;

  const choose = (mine: boolean) => {
    if (mine === own) return;
    setOwn(selected.id, kind, mine);
    if (!mine) {
      notify(`${many ? `These ${count} photos use` : `${selected.name} uses`} the default ${noun} again.`, {
        label: "Undo",
        run: () => useWorkspaceStore.getState().undo(),
      });
    }
  };

  return (
    <section className="setting-section edit-scope" aria-label={`Who the ${noun} applies to`}>
      <Segmented
        label={`Apply the ${noun} to`}
        options={[
          { value: false, label: "All photos" },
          { value: true, label: many ? `These ${count} photos` : "This photo" },
        ]}
        value={own}
        onChange={choose}
      />
      {own ? (
        <p className="field-hint">
          {many ? (
            <>
              Changes apply to the <strong>{count} selected photos</strong>, each as its own {noun}.
            </>
          ) : (
            <>
              Only <strong>{selected.name}</strong> uses this {noun}.
            </>
          )}{" "}
          Other photos use {describe(fallback)}.{" "}
          <button
            type="button"
            className="inline-link"
            onClick={() => {
              useForAll(selected.id, kind);
              notify(`Every photo without its own ${noun} now uses this one.`, {
                label: "Undo",
                run: () => useWorkspaceStore.getState().undo(),
              });
            }}
          >
            Use for all photos
          </button>
        </p>
      ) : (
        <p className="field-hint">
          {others > 0
            ? `Changes apply to every photo except ${others} with ${others === 1 ? "its" : "their"} own ${noun}.`
            : many
              ? `Changes apply to every photo. Choose "These ${count} photos" to give them their own.`
              : `Changes apply to every photo. Choose "This photo" to give ${selected.name} its own.`}
        </p>
      )}
    </section>
  );
}
