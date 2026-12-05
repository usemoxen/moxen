//! Rebindable shortcuts (`ui.key*` settings), in the grammar the TUI reads
//! too (`src/core/keychords.ts`): modifiers and one key joined by `+`
//! (`mod+p`, `ctrl+shift+k`, `mod+,`). `mod` is the platform's shortcut
//! modifier: Cmd on macOS, Ctrl elsewhere.

/// The shortcuts the desktop answers, by setting key, with their defaults
/// (the same as core's `KEY_DEFAULTS`).
pub const PALETTE: (&str, &str) = ("ui.keyPalette", "mod+p");
pub const NEW_THREAD: (&str, &str) = ("ui.keyNewThread", "mod+n");
pub const SIDEBAR: (&str, &str) = ("ui.keySidebar", "mod+b");
pub const SETTINGS: (&str, &str) = ("ui.keySettings", "mod+,");
pub const TASKS: (&str, &str) = ("ui.keyTasks", "ctrl+t");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chord {
    pub primary: bool,
    pub ctrl: bool,
    pub cmd: bool,
    pub alt: bool,
    pub shift: bool,
    /// Lowercase: one character, or a name (`tab`, `enter`, `f2`).
    pub key: String,
}

const MODIFIERS: [&str; 9] = [
    "mod", "ctrl", "control", "cmd", "command", "alt", "option", "opt", "shift",
];
const NAMED: [&str; 16] = [
    "tab",
    "space",
    "enter",
    "return",
    "escape",
    "esc",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];

impl Chord {
    /// A chord from its text, or None when it does not read as one.
    pub fn parse(text: &str) -> Option<Self> {
        let raw = text.trim().to_lowercase();
        if raw.is_empty() {
            return None;
        }
        let mut parts: Vec<String> = if let Some(head) = raw.strip_suffix("++") {
            let mut parts: Vec<String> = head.split('+').map(str::to_string).collect();
            parts.push("+".into());
            parts
        } else {
            raw.split('+').map(str::to_string).collect()
        };
        if parts.iter().any(String::is_empty) {
            return None;
        }
        let key = parts.pop()?;
        if MODIFIERS.contains(&key.as_str())
            || parts.iter().any(|m| !MODIFIERS.contains(&m.as_str()))
        {
            return None;
        }
        let function = key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n));
        if key.chars().count() != 1 && !NAMED.contains(&key.as_str()) && !function {
            return None;
        }
        let has = |names: &[&str]| parts.iter().any(|m| names.contains(&m.as_str()));
        Some(Self {
            primary: has(&["mod"]),
            ctrl: has(&["ctrl", "control"]),
            cmd: has(&["cmd", "command"]),
            alt: has(&["alt", "option", "opt"]),
            shift: has(&["shift"]),
            key: match key.as_str() {
                "return" => "enter".into(),
                "esc" => "escape".into(),
                _ => key,
            },
        })
    }

    /// Whether a key press is this chord, given the modifiers held. `cmd` is
    /// Rune's primary modifier (⌘ on macOS, Ctrl elsewhere, where `ctrl`
    /// is set with it); `mac` says which.
    pub fn matches(
        &self,
        key: &str,
        cmd: bool,
        ctrl: bool,
        alt: bool,
        shift: bool,
        mac: bool,
    ) -> bool {
        if !key.eq_ignore_ascii_case(&self.key) {
            return false;
        }
        // What the primary modifier must be: `mod`, Cmd on a Mac, Ctrl
        // elsewhere (where Ctrl is the primary).
        let want_primary = self.primary || (self.cmd && mac) || (self.ctrl && !mac);
        if self.cmd && !mac {
            return false;
        }
        let ctrl_ok = if mac { ctrl == self.ctrl } else { true };
        // Shift only counts for a named key: a letter's case already says it.
        let shift_ok = self.key.chars().count() == 1 || shift == self.shift;
        cmd == want_primary && ctrl_ok && alt == self.alt && shift_ok
    }
}

/// The chord a setting holds, else its default.
pub fn chord(value: Option<&str>, default: &str) -> Chord {
    value
        .and_then(Chord::parse)
        .or_else(|| Chord::parse(default))
        .expect("every default is a chord")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_grammar_the_tui_reads() {
        let p = Chord::parse("Mod+P").unwrap();
        assert!(p.primary && p.key == "p");
        assert_eq!(Chord::parse("mod+,").unwrap().key, ",");
        assert_eq!(Chord::parse("mod++").unwrap().key, "+");
        for bad in ["", "ctrl", "ctrl+", "hyper+p", "ctrl+pp"] {
            assert!(Chord::parse(bad).is_none(), "{bad}");
        }
        for (_, default) in [PALETTE, NEW_THREAD, SIDEBAR, SETTINGS, TASKS] {
            assert!(Chord::parse(default).is_some(), "{default}");
        }
    }

    #[test]
    fn mod_is_cmd_on_a_mac_and_ctrl_elsewhere() {
        let palette = Chord::parse("mod+p").unwrap();
        // ⌘P on a Mac; Ctrl+P (which Rune reports as cmd and ctrl) elsewhere.
        assert!(palette.matches("p", true, false, false, false, true));
        assert!(!palette.matches("p", false, true, false, false, true));
        assert!(palette.matches("p", true, true, false, false, false));
        // ctrl+p on a Mac is the Control key, not ⌘.
        let ctrl = Chord::parse("ctrl+p").unwrap();
        assert!(ctrl.matches("p", false, true, false, false, true));
        assert!(!ctrl.matches("p", true, false, false, false, true));
        // cmd never matches off a Mac.
        assert!(
            !Chord::parse("cmd+k")
                .unwrap()
                .matches("k", true, true, false, false, false)
        );
    }
}
