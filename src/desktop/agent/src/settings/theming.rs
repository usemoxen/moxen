//! The Theming page, as the v3 redesign draws it: Match system with a slot
//! for each appearance (While dark / While light), the slot being edited
//! ringed in the accent, and a grid of every theme drawn in its own colours
//! to pick that slot's theme. The terminal app's own theme sits below.

use moxen_agent_data::{language, settings::Snapshot};
use moxen_ui::{
    Palette, Theme, field, icons,
    themes::{self, SPECS},
    tokens::{radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::render;

/// A theme as the grid offers it: its id (None for Moxen's own), name,
/// appearance and the palette it paints.
struct Choice {
    id: Option<&'static str>,
    label: &'static str,
    light: bool,
    palette: Palette,
}

fn choices() -> Vec<Choice> {
    let mut out = vec![
        Choice {
            id: None,
            label: "Moxen Dark",
            light: false,
            palette: Theme::Dark.own_palette(),
        },
        Choice {
            id: None,
            label: "Moxen Light",
            light: true,
            palette: Theme::Light.own_palette(),
        },
    ];
    for spec in &SPECS {
        let base = if spec.light {
            Theme::Light
        } else {
            Theme::Dark
        }
        .own_palette();
        out.push(Choice {
            id: Some(spec.id),
            label: spec.label,
            light: spec.light,
            palette: themes::apply(base, spec),
        });
    }
    out
}

fn chosen_label(id: Option<&str>, light: bool) -> &'static str {
    match id.and_then(|id| SPECS.iter().find(|s| s.id == id)) {
        Some(spec) => spec.label,
        None if light => "Moxen Light",
        None => "Moxen Dark",
    }
}

fn chosen_palette(id: Option<&str>, light: bool) -> Palette {
    let base = if light { Theme::Light } else { Theme::Dark }.own_palette();
    match id.and_then(|id| SPECS.iter().find(|s| s.id == id)) {
        Some(spec) => themes::apply(base, spec),
        None => base,
    }
}

fn swatches(p: &Palette) -> El {
    let mut out = row().gap(3.);
    for color in [p.surface_canvas, p.accent, p.diff_add, p.diff_del] {
        out = out.child(
            el().size(11., 11.)
                .radius(3.)
                .fill(color)
                .border_sides([1., 1., 1., 1.], p.line_2),
        );
    }
    out
}

fn titled(title: &str, right: Option<El>, body: El, theme: Theme) -> El {
    let t = theme.palette();
    let mut head = row()
        .w_full()
        .items_center()
        .gap(8.)
        .px(4.)
        .pt(8.)
        .child(text(title.to_string()).font(type_::SECTION).color(t.ink_1));
    if let Some(right) = right {
        head = head.child(el().grow(1.)).child(right);
    }
    col().w_full().gap(8.).child(head).child(body)
}

pub fn view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let t = theme.palette();
    let spanish = language::spanish();
    let matching = s.theme.is_none();
    // The slot the grid picks for: the chosen one while matching the
    // system, else the appearance the window is fixed to.
    let editing_light = if matching {
        s.theming_light
    } else {
        s.theme == Some(Theme::Light)
    };
    let mut out = vec![];

    // -- Appearance: Match system and the two slots.
    let switch = rune_kit::Switch::new(matching)
        .hide_label()
        .label("Match system")
        .on_toggle(move |s: &mut State| {
            s.theme = if s.theme.is_none() {
                Some(if s.theming_light {
                    Theme::Light
                } else {
                    Theme::Dark
                })
            } else {
                None
            };
        })
        .build(&moxen_ui::kit::kit(theme));
    let head = row()
        .key("theming-match")
        .w_full()
        .items_center()
        .gap(12.)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    text(if spanish {
                        "Seguir al sistema"
                    } else {
                        "Match system"
                    })
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
                )
                .child(
                    text(if spanish {
                        "Cambia entre dos temas según la apariencia de macOS"
                    } else {
                        "Switch between two themes as macOS changes appearance"
                    })
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        )
        .child(switch);
    let mut slots = row().w_full().gap(10.);
    for light in [false, true] {
        let id = if light { s.theme_light } else { s.theme_dark };
        let editing = editing_light == light;
        let words = match (matching, light, spanish) {
            (true, false, false) => "While macOS is dark",
            (true, true, false) => "While macOS is light",
            (true, false, true) => "Con macOS en oscuro",
            (true, true, true) => "Con macOS en claro",
            (false, false, false) => "Dark",
            (false, true, false) => "Light",
            (false, false, true) => "Oscuro",
            (false, true, true) => "Claro",
        };
        slots = slots.child(
            moxen_ui::controls::button(
                row()
                    .grow(1.)
                    .min_w(0.)
                    .items_center()
                    .gap(12.)
                    .px(12.)
                    .py(10.)
                    .radius(radius::MD)
                    .fill(t.surface_raised_2)
                    .border_sides(
                        [1.5, 1.5, 1.5, 1.5],
                        if editing { t.accent } else { t.line_1 },
                    ),
                &format!("theming-slot-{}", if light { "light" } else { "dark" }),
                words,
                t,
            )
            .checked(editing)
            .on_press(move |s: &mut State| {
                s.theming_light = light;
                if s.theme.is_some() {
                    s.theme = Some(if light { Theme::Light } else { Theme::Dark });
                }
            })
            .child(
                el().size(30., 30.)
                    .center()
                    .radius(radius::SM)
                    .fill(t.surface_raised)
                    .child(
                        icon(if light { &icons::SUN } else { &icons::MOON }, 14.).color(t.ink_2),
                    ),
            )
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(text(words).font(type_::SMALL).color(t.ink_3))
                    .child(
                        text(chosen_label(id, light))
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .truncate(),
                    ),
            )
            .child(swatches(&chosen_palette(id, light))),
        );
    }
    out.push(titled(
        if spanish { "Apariencia" } else { "Appearance" },
        None,
        field::group(
            "theming-appearance",
            None,
            None,
            vec![
                col()
                    .w_full()
                    .gap(12.)
                    .px(16.)
                    .py(14.)
                    .child(head)
                    .child(slots),
            ],
            theme,
        ),
        theme,
    ));

    // -- The grid: the editing slot's appearance first.
    let all = choices();
    let mut grid = col().w_full().gap(10.);
    for light in [editing_light, !editing_light] {
        let group: Vec<&Choice> = all.iter().filter(|c| c.light == light).collect();
        grid = grid.child(
            row()
                .items_center()
                .gap(6.)
                .pt(4.)
                .child(icon(if light { &icons::SUN } else { &icons::MOON }, 12.).color(t.ink_3))
                .child(
                    text(match (light, spanish) {
                        (false, false) => "Dark themes",
                        (true, false) => "Light themes",
                        (false, true) => "Temas oscuros",
                        (true, true) => "Temas claros",
                    })
                    .font(type_::SMALL)
                    .color(t.ink_3),
                )
                .child(
                    text(group.len().to_string())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
        let columns = if width > 900. { 4 } else { 3 };
        for chunk in group.chunks(columns) {
            let mut line = row().w_full().gap(10.);
            for choice in chunk {
                line = line.child(card(s, choice, editing_light, t));
            }
            for _ in chunk.len()..columns {
                line = line.child(el().grow(1.).min_w(0.));
            }
            grid = grid.child(line);
        }
    }
    let title = match (editing_light, spanish) {
        (false, false) => "Theme while macOS is dark",
        (true, false) => "Theme while macOS is light",
        (false, true) => "Tema con macOS en oscuro",
        (true, true) => "Tema con macOS en claro",
    };
    out.push(titled(
        title,
        Some(
            text(if spanish {
                "El fondo está en Interfaz"
            } else {
                "Backdrop lives in Interface"
            })
            .font(type_::SMALL)
            .color(t.ink_3),
        ),
        grid,
        theme,
    ));

    // -- The terminal app's own theme, a server setting.
    if let Some(view) = snapshot.find("ui.theme").filter(|v| !v.hidden) {
        let rows = render::setting_row_described(
            s.source.server(),
            &s.settings,
            snapshot,
            view,
            Some(if spanish {
                "Los colores de la app de terminal"
            } else {
                "The colours the terminal app draws in"
            }),
            theme,
            width,
            popups,
        );
        out.push(titled(
            "Terminal",
            None,
            field::group("theming-terminal", None, None, rows, theme),
            theme,
        ));
    }
    out
}

/// One theme's card: a miniature window in its own colours, its name and a
/// radio; a badge when the other appearance uses it.
fn card(s: &State, choice: &Choice, editing_light: bool, t: Palette) -> El {
    let p = &choice.palette;
    let chosen = if choice.light {
        s.theme_light == choice.id
    } else {
        s.theme_dark == choice.id
    };
    // The ring marks the slot being edited; the other slot's theme carries
    // a badge instead, as the mockup does.
    let chosen_here = chosen && choice.light == editing_light;
    let badge = (chosen && !chosen_here).then(|| {
        let spanish = language::spanish();
        row()
            .absolute(8., 52.)
            .items_center()
            .gap(4.)
            .px(6.)
            .py(2.)
            .radius(radius::SM)
            .fill(t.surface_float)
            .border_sides([1., 1., 1., 1.], t.line_2)
            .child(
                icon(
                    if choice.light {
                        &icons::SUN
                    } else {
                        &icons::MOON
                    },
                    10.,
                )
                .color(t.ink_2),
            )
            .child(
                text(match (choice.light, spanish) {
                    (true, false) => "Used while light",
                    (false, false) => "Used while dark",
                    (true, true) => "En uso en claro",
                    (false, true) => "En uso en oscuro",
                })
                .font(type_::MICRO)
                .color(t.ink_1),
            )
    });
    let line = |w: f32, color| el().h(3.).w(w).radius(2.).fill(color);
    let mini = row()
        .w_full()
        .h(84.)
        .fill(p.surface_canvas)
        .children(badge)
        .child(
            col()
                .w(26.)
                .h_full()
                .gap(4.)
                .pt(10.)
                .px(6.)
                .fill(p.surface_sidebar)
                .border_sides([0., 1., 0., 0.], p.line_1)
                .child(line(12., p.accent))
                .child(line(14., p.ink_3))
                .child(line(10., p.ink_3)),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(5.)
                .px(10.)
                .pt(10.)
                .child(row().w_full().justify_end().child(line(40., p.ink_2)))
                .child(line(110., p.ink_2))
                .child(line(80., p.syn_keyword))
                .child(line(70., p.diff_add))
                .child(line(60., p.diff_del))
                .child(
                    row()
                        .w_full()
                        .h(12.)
                        .mt(4.)
                        .radius(4.)
                        .fill(p.surface_raised_2)
                        .justify_end()
                        .items_center()
                        .pr(4.)
                        .child(el().size(5., 5.).radius(radius::FULL).fill(p.accent)),
                ),
        );
    let id = choice.id;
    let light = choice.light;
    let key = format!("theme-{}", choice.label.to_lowercase().replace(' ', "-"));
    moxen_ui::controls::button(
        col()
            .grow(1.)
            .min_w(0.)
            .padding(if chosen_here { 2. } else { 1. })
            .radius(radius::MD + 2.)
            .fill(if chosen_here { t.accent } else { t.line_1 }),
        &key,
        choice.label,
        t,
    )
    .checked(chosen_here)
    // The ring is the tile's own fill: the shared button hover would paint
    // over it, so the chosen tile keeps its accent under the pointer and an
    // unchosen one only brightens its edge.
    .hover_fill(if chosen_here { t.accent } else { t.line_2 })
    .press_fill(if chosen_here { t.accent } else { t.line_2 })
    .on_press(move |s: &mut State| {
        if light {
            s.theme_light = id;
        } else {
            s.theme_dark = id;
        }
        s.theming_light = light;
        if s.theme.is_some() {
            s.theme = Some(if light { Theme::Light } else { Theme::Dark });
        }
    })
    .child(
        col()
            .w_full()
            .radius(radius::MD)
            .clip_rounded(radius::MD)
            .child(mini)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .px(12.)
                    .py(9.)
                    .fill(t.surface_raised)
                    .child(
                        text(choice.label)
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        el().size(14., 14.)
                            .center()
                            .radius(radius::FULL)
                            .border_sides(
                                [1.5, 1.5, 1.5, 1.5],
                                if chosen_here { t.accent } else { t.ink_3 },
                            )
                            .children(
                                chosen_here
                                    .then(|| el().size(6., 6.).radius(radius::FULL).fill(t.accent)),
                            ),
                    ),
            ),
    )
}
