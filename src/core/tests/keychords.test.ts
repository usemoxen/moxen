import { describe, expect, it } from "vitest";
import { KEY_DEFAULTS, matchesTerminal, parseChord } from "../keychords.js";
import { SETTINGS, parseSettingValue } from "../configschema.js";

describe("key chords", () => {
  it("reads modifiers and one key, in any case and order", () => {
    expect(parseChord("Mod+P")).toEqual({ mod: true, ctrl: false, cmd: false, alt: false, shift: false, key: "p" });
    expect(parseChord("shift+ctrl+k")).toMatchObject({ ctrl: true, shift: true, key: "k" });
    expect(parseChord("mod+,")).toMatchObject({ mod: true, key: "," });
    expect(parseChord("alt+enter")).toMatchObject({ alt: true, key: "enter" });
    expect(parseChord("mod++")).toMatchObject({ mod: true, key: "+" });
  });

  it("refuses what is not a chord", () => {
    for (const bad of ["", "ctrl", "ctrl+", "hyper+p", "ctrl+pp", "mod+shift"]) expect(parseChord(bad)).toBeNull();
  });

  it("every default is a chord", () => {
    for (const value of Object.values(KEY_DEFAULTS)) expect(parseChord(value)).not.toBeNull();
  });

  it("matches the terminal the way the hardcoded keys did", () => {
    const palette = parseChord("mod+p");
    expect(matchesTerminal(palette, { name: "p", ctrl: true })).toBe(true);
    expect(matchesTerminal(palette, { name: "p", meta: true })).toBe(true);
    expect(matchesTerminal(palette, { name: "p" })).toBe(false);
    const tasks = parseChord("ctrl+t");
    expect(matchesTerminal(tasks, { name: "t", ctrl: true })).toBe(true);
    expect(matchesTerminal(tasks, { name: "t", meta: true })).toBe(false);
    // Cmd never reaches a terminal.
    expect(matchesTerminal(parseChord("cmd+k"), { name: "k", ctrl: true })).toBe(false);
  });

  it("config set refuses a key setting that is not a chord", () => {
    const descriptor = SETTINGS.find((one) => one.key === "ui.keyPalette")!;
    expect(parseSettingValue(descriptor, "ctrl+k")).toBe("ctrl+k");
    expect(() => parseSettingValue(descriptor, "ctrl+")).toThrow(/key chord/);
  });
});
