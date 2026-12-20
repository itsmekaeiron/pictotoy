// Which keys belong to the app and which to the focused control.

/** Inputs that take typed text; sliders, checkboxes and buttons don't. */
const TEXT_INPUTS = new Set(["text", "search", "email", "url", "tel", "password", "number"]);

/**
 * Whether a key belongs to the focused control rather than to the app. Text fields and lists
 * keep every key; a slider or checkbox keeps its plain keys (arrows, space) but lets Ctrl
 * shortcuts (undo, copy and paste edits) through.
 */
export function isTyping(event: KeyboardEvent) {
  const target = event.target as HTMLElement;
  if (target.tagName === "INPUT" && !TEXT_INPUTS.has((target as HTMLInputElement).type)) return !(event.ctrlKey || event.metaKey);
  return (
    ["INPUT", "SELECT", "TEXTAREA"].includes(target.tagName) ||
    target.isContentEditable ||
    !!target.closest?.('[role="menu"], [role="dialog"], [role="listbox"]')
  );
}
