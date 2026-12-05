/**
 * Key chords for the shortcuts a person can rebind (`ui.key*` settings), in
 * one grammar both clients read: modifiers and a key joined by `+`
 * (`mod+p`, `ctrl+shift+k`, `alt+e`, `mod+,`).
 *
 * `mod` is the platform's shortcut modifier: Cmd in the macOS desktop app,
 * Ctrl in the terminal and on Windows. `cmd` only ever matches in the macOS
 * desktop app, since a terminal never receives it.
 */

export interface KeyChord {
  readonly mod: boolean;
  readonly ctrl: boolean;
  readonly cmd: boolean;
  readonly alt: boolean;
  readonly shift: boolean;
  /** The key itself, lowercase: a letter, digit or punctuation mark, or a name (`tab`, `space`, `f2`). */
  readonly key: string;
}

const MODIFIERS = new Set(["mod", "ctrl", "control", "cmd", "command", "alt", "option", "opt", "shift"]);
const NAMED = new Set(["tab", "space", "enter", "return", "escape", "esc", "backspace", "delete", "up", "down", "left", "right", "home", "end", "pageup", "pagedown"]);

/** A chord from its text, or null when it does not read as one (no key, an unknown name, a modifier alone). */
export function parseChord(text: string): KeyChord | null {
  const raw = text.trim().toLowerCase();
  if (raw.length === 0) return null;
  // `mod++` is mod and the plus key: split on a `+` that has something after it.
  const parts = raw.endsWith("++") ? [...raw.slice(0, -2).split("+"), "+"] : raw.split("+");
  if (parts.some((part) => part.length === 0)) return null;
  const key = parts[parts.length - 1]!;
  const mods = parts.slice(0, -1);
  if (MODIFIERS.has(key) || mods.some((one) => !MODIFIERS.has(one))) return null;
  const single = [...key].length === 1;
  const named = NAMED.has(key) || /^f([1-9]|1[0-9]|2[0-4])$/.test(key);
  if (!single && !named) return null;
  const has = (...names: string[]): boolean => mods.some((one) => names.includes(one));
  return {
    mod: has("mod"),
    ctrl: has("ctrl", "control"),
    cmd: has("cmd", "command"),
    alt: has("alt", "option", "opt"),
    shift: has("shift"),
    key: key === "return" ? "enter" : key === "esc" ? "escape" : key,
  };
}

/** The rebindable shortcuts and their defaults, by setting key. */
export const KEY_DEFAULTS = {
  "ui.keyPalette": "mod+p",
  "ui.keyNewThread": "mod+n",
  "ui.keySidebar": "mod+b",
  "ui.keySettings": "mod+,",
  "ui.keyTasks": "ctrl+t",
  "ui.keyExternalEditor": "ctrl+o",
} as const;

export type KeySetting = keyof typeof KEY_DEFAULTS;

/** A key event as the terminal reports it (OpenTUI's `name`, `ctrl`, `meta` = Alt, `shift`). */
export interface TerminalKey {
  readonly name?: string;
  readonly sequence?: string;
  readonly ctrl?: boolean;
  readonly meta?: boolean;
  readonly shift?: boolean;
}

/**
 * Whether a terminal key event is this chord. `mod` is Ctrl here, and Alt
 * too, as Ctrl+P / Alt+P always both opened the palette; `cmd` never
 * reaches a terminal, so a chord that needs it never matches.
 */
export function matchesTerminal(chord: KeyChord | null, key: TerminalKey): boolean {
  if (chord === null || chord.cmd) return false;
  const name = (key.name ?? key.sequence ?? "").toLowerCase();
  const wanted = chord.key === "enter" ? ["enter", "return"] : [chord.key];
  if (!wanted.includes(name) && !(chord.key.length === 1 && key.sequence === chord.key)) return false;
  const ctrl = key.ctrl === true;
  const alt = key.meta === true;
  if (chord.shift !== (key.shift === true) && chord.key.length > 1) return false;
  if (chord.mod) return (ctrl || alt) && (chord.ctrl ? ctrl : true) && (chord.alt ? alt : true);
  return ctrl === chord.ctrl && alt === chord.alt;
}
