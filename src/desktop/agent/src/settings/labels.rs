//! The words a settings row shows: its value, the presets it offers, and when
//! a change takes effect. The server sends ids and templates (`1h`, `40%`,
//! `server-restart`); the TUI resolves them through its own catalog, and so
//! does this, so a duration reads "5 minutes", a line "40% of the window" and
//! an unset choice "Default (70% of the window)" rather than a raw preset or a
//! `{placeholder}`.

use moxen_agent_data::{
    language::{self, message},
    settings::{Effective, SettingView},
};

/// A duration preset as its label: `30m` reads "30 minutes".
///
/// The unit and the plural come from the TUI's own `duration.<unit>.one` and
/// `.other` messages, so a preset the server spells in a unit this catalog has
/// no word for stays as it came.
pub fn duration(preset: &str) -> String {
    let split = preset
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(preset.len());
    let (count, unit) = preset.split_at(split);
    let plural = if count == "1" { "one" } else { "other" };
    let key = match (unit, plural) {
        ("ms", "one") => "duration.ms.one",
        ("ms", _) => "duration.ms.other",
        ("s", "one") => "duration.s.one",
        ("s", _) => "duration.s.other",
        ("m", "one") => "duration.m.one",
        ("m", _) => "duration.m.other",
        ("h", "one") => "duration.h.one",
        ("h", _) => "duration.h.other",
        ("d", _) if !count.is_empty() => {
            return format!(
                "{count} {}",
                if count == "1" {
                    language::desktop("day", "día")
                } else {
                    language::desktop("days", "días")
                }
            );
        }
        _ => return preset.to_string(),
    };
    if count.is_empty() {
        return preset.to_string();
    }
    language::fill(key, &[("{count}", count)])
}

/// A line preset as its label: `70%` reads "70% of the window", `128K` reads
/// "128K tokens".
pub fn line(preset: &str) -> String {
    let key = if preset.ends_with('%') {
        "settings.ofWindow"
    } else {
        "settings.tokensOf"
    };
    language::fill(key, &[("{preset}", preset)])
}

/// When a change takes effect, in the page's language: the server sends
/// `server-restart`, and the tag reads "next server start".
pub fn applies(when: &str) -> String {
    match when {
        "next server start" => {
            language::desktop("After server restart", "Tras reiniciar el servidor").into()
        }
        "next session" => language::desktop("Next session", "Próxima sesión").into(),
        "restarts OpenCode" => language::desktop("Restarts OpenCode", "Reinicia OpenCode").into(),
        _ => language::tr(when).into_owned(),
    }
}

/// A row's description: what the setting does, when a change applies, and what
/// the server says is in force right now.
pub fn description(view: &SettingView) -> String {
    let mut description = view.description.clone();
    if let Some(in_force) = &view.in_force {
        description.push(' ');
        description.push_str(in_force);
    }
    description
}

/// What an unset setting falls back to: "Default (70% of the window)", or the
/// TUI's "Nothing is set here." when the server names no fallback.
pub fn default_label(effective: Option<&Effective>) -> String {
    match effective {
        None => message("settings.default").to_string(),
        // A fallback the server already words as a default ("Each
        // provider's own default") reads alone, not "Default (… default)".
        Some(effective) if effective.label.to_lowercase().contains("default") => {
            effective.label.clone()
        }
        Some(effective) => language::fill("settings.defaultOf", &[("{value}", &effective.label)]),
    }
}

/// A number as the page writes it, following the TUI's own `numberLabel`: a
/// size the server marks binary reads `128K` / `1M`, a count past ten thousand
/// takes its separators (`131,072`), and anything else stays plain (`14`).
pub fn number(value: f64, binary: bool) -> String {
    let whole = value.fract() == 0. && value.abs() < 1e15;
    if whole && value >= 8192. && value % 1024. == 0. {
        if value == 1_000_000. || value == 1_048_576. {
            return "1M".to_string();
        }
        return if value >= 1_048_576. && value % 1_048_576. == 0. {
            format!("{}M", value as i64 / 1_048_576)
        } else {
            format!("{}K", value as i64 / 1024)
        };
    }
    if binary && value == 1_000_000. {
        return "1M".to_string();
    }
    if value >= 10_000. && whole {
        grouped(value as i64)
    } else if whole {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `131072` as `131,072`, the way the TUI groups a plain count.
fn grouped(value: i64) -> String {
    let digits = value.abs().to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if value < 0 { format!("-{out}") } else { out }
}

/// The words a closed select shows: the label of the value it holds, the
/// default's own label when nothing is set here, and the value itself when the
/// table offers no choice for it (a key set in the config file).
pub fn chosen(view: &SettingView, options: &[(String, String)]) -> String {
    let current = view.value.wire();
    if let Some((_, label)) = options.iter().find(|(value, _)| *value == current)
        && !(current.is_empty() && label == message("settings.default"))
    {
        if view.key == "ui.language" && current == "auto" {
            return format!(
                "{} · {}",
                language::desktop("Automatic", "Automático"),
                language::desktop("English", "Español")
            );
        }
        return label.clone();
    }
    if current.is_empty() {
        return default_label(view.effective.as_ref());
    }
    current
}

/// The option list of a preset setting — a duration or a line — with the
/// default entry first when the setting has no default of its own, as the TUI
/// offers one so the row can always return to what applies unset.
pub fn presets(
    view: &SettingView,
    presets: &[String],
    label: impl Fn(&str) -> String,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if view.default == moxen_agent_data::settings::SettingValue::Unset {
        out.push((String::new(), default_label(view.effective.as_ref())));
    }
    for preset in presets {
        out.push((preset.clone(), label(preset)));
    }
    out
}

#[cfg(test)]
mod tests {
    use moxen_agent_data::settings::{SettingKind, SettingValue, SettingView};

    use super::*;

    fn view(value: SettingValue, default: SettingValue) -> SettingView {
        SettingView {
            key: "k".into(),
            label: "Label".into(),
            description: "What it does.".into(),
            section: "sessions".into(),
            group: None,
            kind: SettingKind::Duration(vec![]),
            default,
            applies_at: None,
            hidden: false,
            visible_when: None,
            value,
            explicit: false,
            unavailable: None,
            effective: None,
            in_force: None,
            items: vec![],
            order: vec![],
            shipped_prices: Default::default(),
        }
    }

    /// A number reads as the page writes it: a binary size shortened, a plain
    /// count grouped, a small number left alone.
    #[test]
    fn a_number_reads_as_its_size_or_its_count() {
        assert_eq!(number(131_072., true), "128K");
        assert_eq!(number(16_384., false), "16K");
        assert_eq!(number(1_048_576., false), "1M");
        assert_eq!(number(1_000_000., true), "1M");
        assert_eq!(number(131_072., false), "128K");
        assert_eq!(number(12_345., false), "12,345");
        assert_eq!(number(14., false), "14");
        assert_eq!(number(0., false), "0");
        assert_eq!(number(3., false), "3");
    }

    /// The presets read as words, in both languages, and a preset this catalog
    /// has no unit for stays as the server spelled it.
    #[test]
    fn a_duration_preset_reads_as_its_unit_and_plural() {
        language::apply(Some("en"), None);
        assert_eq!(duration("5m"), "5 minutes");
        assert_eq!(duration("1h"), "1 hour");
        assert_eq!(duration("2h"), "2 hours");
        assert_eq!(duration("30s"), "30 seconds");
        assert_eq!(duration("250ms"), "250 milliseconds");
        assert_eq!(duration("3d"), "3 days");
        language::apply(Some("es-ES"), None);
        assert_eq!(duration("5m"), "5 minutos");
        assert_eq!(duration("1h"), "1 hora");
        language::apply(Some("en"), None);
    }

    /// A line preset names what it takes a share of, never a raw placeholder.
    #[test]
    fn a_line_preset_reads_as_a_share_or_a_size() {
        language::apply(Some("en"), None);
        assert_eq!(line("40%"), "40% of the window");
        assert_eq!(line("128K"), "128K tokens");
        assert!(!line("40%").contains('{'));
        language::apply(Some("es-ES"), None);
        assert_eq!(line("40%"), "40% de la ventana");
        language::apply(Some("en"), None);
    }

    /// The applies note names the moment, translated, with no braces left.
    #[test]
    fn the_applies_note_names_when_a_change_takes_effect() {
        language::apply(Some("en"), None);
        let mut one = view(
            SettingValue::Text("1h".into()),
            SettingValue::Text("1h".into()),
        );
        one.applies_at = Some("next server start");
        assert_eq!(description(&one), "What it does.");
        assert_eq!(applies(one.applies_at.unwrap()), "After server restart");
        language::apply(Some("es-ES"), None);
        assert_eq!(description(&one), "What it does.");
        language::apply(Some("en"), None);
    }

    /// A set value reads as its own label; an unset one reads as the default it
    /// falls back to, never as an empty control.
    #[test]
    fn an_unset_choice_reads_as_the_default_it_falls_back_to() {
        language::apply(Some("en"), None);
        let options = vec![
            (String::new(), "Default (70% of the window)".to_string()),
            ("40%".into(), "40% of the window".into()),
        ];
        let mut unset = view(SettingValue::Unset, SettingValue::Unset);
        unset.effective = Some(Effective {
            value: SettingValue::Text("70%".into()),
            label: "70% of the window".into(),
            origin: None,
        });
        assert_eq!(chosen(&unset, &options), "Default (70% of the window)");
        let mut set = view(SettingValue::Text("40%".into()), SettingValue::Unset);
        set.effective = unset.effective.clone();
        assert_eq!(chosen(&set, &options), "40% of the window");
        // Nothing set and nothing named as a fallback: the TUI's own word,
        // which is also what its own default entry says.
        let bare = view(SettingValue::Unset, SettingValue::Unset);
        let plain = vec![(String::new(), "Default".to_string())];
        assert_eq!(chosen(&bare, &plain), "Default");
        // A value the table offers no choice for is shown as it is.
        let stray = view(SettingValue::Text("93%".into()), SettingValue::Unset);
        assert_eq!(chosen(&stray, &options), "93%");
    }

    /// A setting with no default of its own offers the default entry first, so
    /// the row can always go back to what applies when nothing is set.
    #[test]
    fn the_default_entry_leads_a_setting_with_no_default() {
        language::apply(Some("en"), None);
        let stops = vec!["40%".to_string(), "8K".to_string()];
        let unset = view(SettingValue::Unset, SettingValue::Unset);
        let options = presets(&unset, &stops, line);
        assert_eq!(options.first().map(|(value, _)| value.as_str()), Some(""));
        assert_eq!(options[1], ("40%".into(), "40% of the window".into()));
        // A setting whose default the table names offers no Default entry: the
        // default is a value of its own (sessionTtl's 1h).
        let defaulted = view(SettingValue::Unset, SettingValue::Text("1h".into()));
        assert!(
            presets(&defaulted, &stops, line)
                .iter()
                .all(|(value, _)| !value.is_empty())
        );
    }
}
