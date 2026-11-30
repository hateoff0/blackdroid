export interface Shortcut {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
  key: string;
}

const FUNCTION_KEY = /^f([1-9]|1[0-2])$/;
const MODIFIERS = new Set(["ctrl", "control", "alt", "shift", "meta", "super", "win"]);
const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph"]);

export function isModifierKey(key: string): boolean {
  return MODIFIER_KEYS.has(key);
}

export function parseShortcut(raw: string): Shortcut | null {
  const parts = raw.split("+").map((part) => part.trim());
  const key = parts.pop()?.toLowerCase() ?? "";
  if (!parts.length || !key || !parts.every((part) => MODIFIERS.has(part.toLowerCase()))) return null;
  const shortcut: Shortcut = { ctrl: false, alt: false, shift: false, meta: false, key };
  for (const part of parts) {
    const modifier = part.toLowerCase();
    if (modifier === "ctrl" || modifier === "control") shortcut.ctrl = true;
    else if (modifier === "alt") shortcut.alt = true;
    else if (modifier === "shift") shortcut.shift = true;
    else shortcut.meta = true;
  }
  return shortcut;
}

export function matchesShortcut(event: KeyboardEvent, raw: string): boolean {
  const shortcut = parseShortcut(raw);
  if (!shortcut) return false;
  return (
    event.ctrlKey === shortcut.ctrl &&
    event.altKey === shortcut.alt &&
    event.shiftKey === shortcut.shift &&
    event.metaKey === shortcut.meta &&
    event.key.toLowerCase() === shortcut.key
  );
}

/// Capture the next key press as a config value. Shell keys are bare F1..F12;
/// launcher keys need Ctrl, Alt or Meta so they cannot fire while typing.
export function shortcutFromEvent(event: KeyboardEvent, shellOnly: boolean): string | null {
  const key = event.key;
  if (isModifierKey(key)) return null;
  const lower = key.toLowerCase();
  const functionKey = FUNCTION_KEY.test(lower);
  if (shellOnly) {
    if (event.ctrlKey || event.altKey || event.shiftKey || event.metaKey) return null;
    return functionKey ? key.toUpperCase() : null;
  }
  if (!(event.ctrlKey || event.altKey || event.metaKey)) return null;
  if (!functionKey && !/^[a-z0-9]$/.test(lower)) return null;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("Ctrl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (event.metaKey) parts.push("Meta");
  parts.push(key.toUpperCase());
  return parts.join("+");
}
