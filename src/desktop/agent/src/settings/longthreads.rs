//! The Long threads page, as the v3 redesign draws it: a diagram of an
//! example thread's window with both lines on it, the two settings cards
//! (moving to a fresh thread, compacting in place) and a table of what each
//! provider sets for itself or follows from the settings above.

use moxen_agent_data::{
    language,
    settings::{SettingKind, SettingValue, SettingView, Snapshot},
};
use moxen_ui::{
    Theme,
    controls::button,
    field, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::{Ui, render};

/// The window the diagram measures a size against when a line is a token
/// count rather than a share: a common model window, so the picture stays
/// honest about where a fixed size falls.
const EXAMPLE_WINDOW: f64 = 200_000.;

/// The settings the page is about, in the order the cards show them.
const HANDOFF: &str = "longThreads.handoff";
const CONTEXT_NOTIFICATIONS: &str = "longThreads.contextNotifications";
const HANDOFF_AT: &str = "longThreads.handoffAt";
const COMPACTION: &str = "longThreads.compaction";
const COMPACT_AT: &str = "longThreads.compactAt";

pub fn view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let ui = &s.settings;
    let mut out = vec![diagram(snapshot, theme)];
    out.push(card(
        s,
        ui,
        snapshot,
        "long-fresh",
        language::desktop("Moving to a fresh thread", "Pasar a un hilo nuevo"),
        &[
            (
                HANDOFF,
                language::desktop(
                    "Move to a fresh thread opened with a summary",
                    "Pasa a un hilo nuevo que empieza con un resumen",
                ),
            ),
            (
                CONTEXT_NOTIFICATIONS,
                language::desktop(
                    "Notify when a thread nears compaction or hand off",
                    "Avisa cuando un hilo se acerca a compactar o traspasar",
                ),
            ),
            (
                HANDOFF_AT,
                language::desktop(
                    "A share of the model's window, or a fixed size",
                    "Una parte de la ventana del modelo, o un tamaño fijo",
                ),
            ),
        ],
        theme,
        width,
        popups,
    ));
    out.push(card(
        s,
        ui,
        snapshot,
        "long-compact",
        language::desktop("Compacting in place", "Compactar en el mismo hilo"),
        &[
            (
                COMPACTION,
                language::desktop(
                    "Who compacts a thread as it fills",
                    "Quién compacta un hilo según se llena",
                ),
            ),
            (
                COMPACT_AT,
                language::desktop("Used when Moxen compacts", "Se usa cuando compacta Moxen"),
            ),
        ],
        theme,
        width,
        popups,
    ));
    if let Some(table) = per_provider(snapshot, theme) {
        out.push(table);
    }
    // Anything else the server files under the section (a newer server's
    // setting) still gets its row, under the cards.
    let rest: Vec<&SettingView> = super::pages::page_rows(snapshot, "long-threads")
        .into_iter()
        .filter(|v| {
            ![
                HANDOFF,
                CONTEXT_NOTIFICATIONS,
                HANDOFF_AT,
                COMPACTION,
                COMPACT_AT,
            ]
            .contains(&v.key.as_str())
        })
        .collect();
    if !rest.is_empty() {
        let mut rows = vec![];
        for v in rest {
            rows.extend(render::setting_row(
                s.source.server(),
                ui,
                snapshot,
                v,
                theme,
                width,
                popups,
            ));
        }
        out.push(field::group("long-more", None, None, rows, theme));
    }
    out
}

/// A titled card of rows for the settings named, with the page's own short
/// descriptions.
#[allow(clippy::too_many_arguments)]
fn card(
    s: &State,
    ui: &Ui,
    snapshot: &Snapshot,
    key: &str,
    title: &str,
    keys: &[(&str, &str)],
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let mut rows = vec![];
    for (setting, short) in keys {
        if let Some(v) = snapshot.find(setting).filter(|v| !v.hidden) {
            rows.extend(render::setting_row_described(
                s.source.server(),
                ui,
                snapshot,
                v,
                Some(&language::tr(short)),
                theme,
                width,
                popups,
            ));
        }
    }
    titled(
        title,
        None,
        field::group(key, None, None, rows, theme),
        theme,
    )
}

/// A section title over its card, with an optional quiet aside after it and
/// an optional element at the right of the title line.
fn titled(title: &str, aside: Option<&str>, body: El, theme: Theme) -> El {
    titled_with(title, aside, None, body, theme)
}

fn titled_with(title: &str, aside: Option<&str>, right: Option<El>, body: El, theme: Theme) -> El {
    let t = theme.palette();
    let mut head = row().w_full().items_center().gap(8.).px(4.).pt(8.).child(
        text(language::tr(title))
            .font(type_::SECTION)
            .color(t.ink_1),
    );
    if let Some(aside) = aside {
        head = head.child(text(language::tr(aside)).font(type_::SMALL).color(t.ink_3));
    }
    if let Some(right) = right {
        head = head.child(el().grow(1.)).child(right);
    }
    col().w_full().gap(8.).child(head).child(body)
}

/// The value in force for a setting: its own, else what the server says
/// applies.
fn in_force(view: Option<&SettingView>) -> Option<String> {
    let view = view?;
    let value = match &view.value {
        SettingValue::Unset => view.effective.as_ref().map(|e| e.value.wire())?,
        value => value.wire(),
    };
    (!value.is_empty()).then_some(value)
}

/// Where a line falls on the example window, from 0 to 1.
fn line_at(line: &str) -> Option<f64> {
    if let Some(pct) = line.strip_suffix('%') {
        return pct
            .trim()
            .parse::<f64>()
            .ok()
            .map(|p| (p / 100.).clamp(0., 1.));
    }
    let tokens = tokens_of(line)?;
    Some((tokens / EXAMPLE_WINDOW).clamp(0.02, 0.98))
}

/// A size as the table writes it (`128K`, `1M`, `65536`) in tokens.
fn tokens_of(line: &str) -> Option<f64> {
    let line = line.trim();
    let (digits, scale) = match line.chars().last()? {
        'K' | 'k' => (&line[..line.len() - 1], 1_000.),
        'M' | 'm' => (&line[..line.len() - 1], 1_000_000.),
        _ => (line, 1.),
    };
    digits.trim().parse::<f64>().ok().map(|n| n * scale)
}

/// A line as a short reading: `60%` or `128K tokens`.
fn line_words(line: &str) -> String {
    if line.ends_with('%') {
        line.to_string()
    } else {
        format!(
            "{line} {}",
            language::tr(language::desktop("tokens", "tokens"))
        )
    }
}

/// The context-window card: an example thread's window with the Hand off and
/// Compact lines on it, labelled, and a sentence on which acts first.
fn diagram(snapshot: &Snapshot, theme: Theme) -> El {
    let t = theme.palette();
    let handoff_on = in_force(snapshot.find(HANDOFF)).as_deref() != Some("off");
    let compaction_on = in_force(snapshot.find(COMPACTION)).as_deref() != Some("off");
    let handoff = in_force(snapshot.find(HANDOFF_AT))
        .filter(|_| handoff_on)
        .and_then(|v| line_at(&v).map(|at| (v, at)));
    let compact = in_force(snapshot.find(COMPACT_AT))
        .filter(|_| compaction_on)
        .and_then(|v| line_at(&v).map(|at| (v, at)));

    // Markers, in window order: (at, label, colour, soft fill).
    let mut marks: Vec<(f64, String, bool)> = vec![];
    if let Some((v, at)) = &handoff {
        marks.push((
            *at,
            format!(
                "{} · {}",
                language::tr(language::desktop("Hand off", "Traspasar")),
                v
            ),
            true,
        ));
    }
    if let Some((v, at)) = &compact {
        marks.push((
            *at,
            format!(
                "{} · {}",
                language::tr(language::desktop("Compact", "Compactar")),
                v
            ),
            false,
        ));
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));

    let grow = |share: f64| (share.max(0.) as f32) * 1000. + 0.001;
    // The label row: a zero-width anchor at each line, its label centred on
    // it.
    let mut labels = row().w_full().h(22.);
    let mut track = row().w_full().h(14.).items_center();
    let mut last = 0.;
    for (at, (pos, label, accent)) in marks.iter().enumerate() {
        let (ink, fill) = if *accent {
            (t.accent_ink, t.accent_soft)
        } else {
            (t.ink_2, t.surface_raised_2)
        };
        labels = labels.child(el().w(0.).grow(grow(pos - last))).child(
            row().w(0.).h_full().justify_center().items_center().child(
                row()
                    .key(format!("long-diagram-label-{at}"))
                    .px(6.)
                    .h(20.)
                    .items_center()
                    .radius(radius::XS)
                    .fill(fill)
                    .child(text(label.clone()).font(type_::SMALL).color(ink).nowrap()),
            ),
        );
        // The stretch before this line: plain track before the first, the
        // accent tint between the two.
        let stretch = if at == 0 { t.line_1 } else { t.accent_soft };
        track = track
            .child(el().w(0.).grow(grow(pos - last)).h(4.).fill(stretch))
            .child(
                el().w(2.)
                    .h(14.)
                    .radius(1.)
                    .fill(if *accent { t.accent } else { t.ink_2 }),
            );
        last = *pos;
    }
    labels = labels.child(el().w(0.).grow(grow(1. - last)));
    // Past the last line: the hatched stretch the window should never reach.
    let mut hatch = row()
        .w(0.)
        .min_w(0.)
        .grow(grow(1. - last))
        .h(6.)
        .gap(4.)
        .items_center()
        .clip_rounded(1.);
    if marks.is_empty() {
        hatch = row().w(0.).grow(1.).h(4.).fill(t.line_1);
    } else {
        // Diagonal hatching, as the mockup draws the stretch past both
        // lines: thin bars leaned 45°, clipped to the band.
        for _ in 0..200 {
            hatch = hatch.child(
                el().w(2.)
                    .h(12.)
                    .fill(t.ink_3)
                    .rotate(std::f32::consts::FRAC_PI_4),
            );
        }
    }
    track = track.child(hatch);

    let ends = row()
        .w_full()
        .child(
            text(language::tr(language::desktop("Empty", "Vacía")))
                .font(type_::SMALL)
                .color(t.ink_3),
        )
        .child(el().grow(1.))
        .child(
            text(language::tr(language::desktop(
                "Full window",
                "Ventana llena",
            )))
            .font(type_::SMALL)
            .color(t.ink_3),
        );

    let note = match (&handoff, &compact) {
        (Some((_, h)), Some((_, c))) if h <= c => language::desktop(
            "Hand off comes first because its line is lower. Past both lines, the lower one acts first.",
            "El traspaso llega antes porque su línea está más abajo. Pasadas las dos, actúa primero la más baja.",
        ),
        (Some(_), Some(_)) => language::desktop(
            "Compacting comes first because its line is lower. Past both lines, the lower one acts first.",
            "La compactación llega antes porque su línea está más abajo. Pasadas las dos, actúa primero la más baja.",
        ),
        (Some(_), None) => language::desktop(
            "Only hand off acts: Moxen does not compact here.",
            "Solo actúa el traspaso: Moxen no compacta aquí.",
        ),
        (None, Some(_)) => language::desktop(
            "Hand off is off, so only compacting acts.",
            "El traspaso está apagado, así que solo actúa la compactación.",
        ),
        (None, None) => language::desktop(
            "Hand off and compacting are both off: a thread fills its window.",
            "Traspaso y compactación están apagados: un hilo llena su ventana.",
        ),
    };

    let body = Elevation::Raised.apply(
        col()
            .key("long-diagram")
            .w_full()
            .px(20.)
            .pt(14.)
            .pb(16.)
            .gap(6.)
            .radius(radius::LG)
            .fill(t.surface_raised)
            .child(labels)
            .child(track)
            .child(ends)
            .child(
                text(language::tr(note))
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .w_full()
                    .wrap()
                    .pt(6.),
            ),
        theme,
    );
    titled(
        language::desktop("Context window", "Ventana de contexto"),
        Some(language::desktop(
            "An example thread's window",
            "La ventana de un hilo de ejemplo",
        )),
        body,
        theme,
    )
}

/// One cell of the per-provider table: what the provider sets (with the
/// accent dot) or the global value it follows (grey).
fn cell(snapshot: &Snapshot, kind: &str, leaf: &str, global: &str, w: f32, theme: Theme) -> El {
    let t = theme.palette();
    let own = snapshot.find(&format!("providers.{kind}.{leaf}"));
    let set = own.filter(|v| v.value != SettingValue::Unset);
    // Followed values read what is in force for the provider (its own
    // fallback, e.g. "Claude Code's own"), else the global one, else the
    // global's named fallback.
    let global_view = snapshot.find(global);
    let (value, view) = match (set, in_force(own)) {
        (Some(v), _) => (Some(v.value.wire()), Some(v)),
        (None, Some(value)) => (Some(value), own),
        (None, None) => (in_force(global_view), global_view),
    };
    let fallback = global_view
        .and_then(|v| v.effective.as_ref())
        .map(|e| e.label.clone());
    let words = match (value, view) {
        (Some(value), Some(view)) => match &view.kind {
            SettingKind::Enum(choices) => match value.as_str() {
                "provider" => language::tr(language::desktop("Provider's own", "La del proveedor"))
                    .to_string(),
                _ => choices
                    .iter()
                    .find(|c| c.value == value)
                    .map_or(value.clone(), |c| c.label.clone()),
            },
            SettingKind::Line(_) => line_words(&value),
            _ => value,
        },
        _ if leaf == "compaction" => {
            language::tr(language::desktop("Provider's own", "La del proveedor")).to_string()
        }
        _ => fallback.unwrap_or_else(|| "—".to_string()),
    };
    let mut out = row().w(w).items_center().gap(6.);
    if set.is_some() {
        out = out.child(el().size(5., 5.).radius(radius::FULL).fill(t.accent));
    }
    out.child(
        text(words)
            .font(type_::UI)
            .color(if set.is_some() { t.ink_1 } else { t.ink_3 })
            .truncate(),
    )
}

/// The table of each provider's own values, set or followed, one row a
/// provider that opens its page.
fn per_provider(snapshot: &Snapshot, theme: Theme) -> Option<El> {
    let t = theme.palette();
    let kinds: Vec<String> = super::rail_sections(Some(snapshot))
        .into_iter()
        .filter_map(|section| section.strip_prefix("provider:").map(str::to_string))
        .filter(|kind| {
            ["handoff", "handoffAt", "compaction", "compactAt"]
                .iter()
                .any(|leaf| snapshot.find(&format!("providers.{kind}.{leaf}")).is_some())
        })
        .collect();
    if kinds.is_empty() {
        return None;
    }
    const COLS: [f32; 4] = [110., 110., 150., 110.];
    let headings = [
        language::desktop("Hand off", "Traspaso"),
        language::desktop("Hand off at", "Traspasar en"),
        language::desktop("Compaction", "Compactación"),
        language::desktop("Compact at", "Compactar en"),
    ];
    let mut head = row().w_full().h(36.).px(16.).items_center().child(
        text(language::tr(language::desktop("Provider", "Proveedor")))
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.),
    );
    for (w, words) in COLS.iter().zip(headings) {
        head = head.child(
            text(language::tr(words))
                .font(type_::SMALL)
                .color(t.ink_3)
                .w(*w),
        );
    }
    head = head.child(el().w(16.));
    let mut rows = vec![head];
    for kind in &kinds {
        let page = format!("provider:{kind}");
        let name = super::nav_label(&page).to_string();
        let open = page.clone();
        let mut line = button(
            row().w_full().h(44.).px(16.).items_center(),
            &format!("long-provider-{kind}"),
            &name,
            t,
        )
        .on_press(move |s: &mut State| super::open(s, &open))
        .child(
            row()
                .grow(1.)
                .min_w(0.)
                .gap(10.)
                .items_center()
                .child(super::providers::provider_tile(kind, t))
                .child(text(name).font(type_::UI_MEDIUM).color(t.ink_1).truncate()),
        );
        for ((leaf, global), w) in [
            ("handoff", HANDOFF),
            ("handoffAt", HANDOFF_AT),
            ("compaction", COMPACTION),
            ("compactAt", COMPACT_AT),
        ]
        .into_iter()
        .zip(COLS)
        {
            line = line.child(cell(snapshot, kind, leaf, global, w, theme));
        }
        line = line.child(icon(&icons::RIGHT, 12.).color(t.ink_3).w(16.));
        rows.push(line);
    }
    let legend = row()
        .items_center()
        .gap(6.)
        .child(el().size(5., 5.).radius(radius::FULL).fill(t.accent))
        .child(
            text(language::tr(language::desktop(
                "Set for that provider; grey follows the settings above",
                "Fijado para ese proveedor; en gris sigue los ajustes de arriba",
            )))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    Some(titled_with(
        language::desktop("Per provider", "Por proveedor"),
        None,
        Some(legend),
        field::group("long-providers", None, None, rows, theme),
        theme,
    ))
}
