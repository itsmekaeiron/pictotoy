import { describe, expect, it } from "vitest";
import { isTyping } from "./keys";

const key = (tagName: string, extra: { type?: string; ctrl?: boolean; dialog?: boolean } = {}) =>
  ({
    target: { tagName, type: extra.type, isContentEditable: false, closest: () => (extra.dialog ? {} : null) },
    ctrlKey: !!extra.ctrl,
    metaKey: false,
  }) as unknown as KeyboardEvent;

describe("keys", () => {
  it("belong to a text field, a select or a dialog", () => {
    expect(isTyping(key("INPUT", { type: "text", ctrl: true }))).toBe(true);
    expect(isTyping(key("TEXTAREA"))).toBe(true);
    expect(isTyping(key("SELECT"))).toBe(true);
    expect(isTyping(key("BUTTON", { dialog: true }))).toBe(true);
  });

  it("let Ctrl shortcuts through from a slider or checkbox, but not their plain keys", () => {
    // After dragging a slider, Ctrl+Z, Ctrl+Shift+C and Ctrl+Shift+V still work.
    expect(isTyping(key("INPUT", { type: "range", ctrl: true }))).toBe(false);
    expect(isTyping(key("INPUT", { type: "checkbox", ctrl: true }))).toBe(false);
    expect(isTyping(key("INPUT", { type: "range" }))).toBe(true);
    expect(isTyping(key("INPUT", { type: "checkbox" }))).toBe(true);
  });

  it("belong to the app elsewhere", () => {
    expect(isTyping(key("BUTTON"))).toBe(false);
    expect(isTyping(key("DIV"))).toBe(false);
  });
});
