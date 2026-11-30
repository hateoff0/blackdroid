import { expect, test } from "bun:test";
import { isModifierKey, matchesShortcut, parseShortcut, shortcutFromEvent } from "./shortcut";

function key(init: KeyboardEventInit): KeyboardEvent {
  return { altKey: false, ctrlKey: false, metaKey: false, shiftKey: false, ...init } as KeyboardEvent;
}

test("shortcut matching respects every modifier", () => {
  expect(parseShortcut("Ctrl+Shift+K")).toEqual({
    ctrl: true,
    alt: false,
    shift: true,
    meta: false,
    key: "k",
  });
  expect(parseShortcut("K")).toBeNull();
  expect(parseShortcut("Ctrl+")).toBeNull();
  expect(matchesShortcut(key({ key: "k", ctrlKey: true }), "Ctrl+K")).toBe(true);
  expect(matchesShortcut(key({ key: "k", ctrlKey: true, shiftKey: true }), "Ctrl+K")).toBe(false);
  expect(matchesShortcut(key({ key: "K", ctrlKey: true, shiftKey: true }), "Ctrl+Shift+K")).toBe(
    true,
  );
});

test("recording rejects bare launcher keys and modifier-only shell keys", () => {
  expect(isModifierKey("Control")).toBe(true);
  expect(isModifierKey("AltGraph")).toBe(true);
  expect(isModifierKey("k")).toBe(false);
  expect(shortcutFromEvent(key({ key: "n" }), false)).toBeNull();
  expect(shortcutFromEvent(key({ key: "n", ctrlKey: true }), false)).toBe("Ctrl+N");
  expect(shortcutFromEvent(key({ key: "F11" }), true)).toBe("F11");
  expect(shortcutFromEvent(key({ key: "F11", ctrlKey: true }), true)).toBeNull();
  expect(shortcutFromEvent(key({ key: "n", ctrlKey: true }), true)).toBeNull();
  expect(shortcutFromEvent(key({ key: "Control", ctrlKey: true }), false)).toBeNull();
});
