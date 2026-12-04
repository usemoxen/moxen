//! The first-run guide: a welcome, the providers to sign in to, the
//! project to build in, the language to read — the TUI's own steps and
//! words, laid out the way the desktop reads.

use moxen_agent_data::{
    catalog::CatalogState,
    language::{self, message},
    model::{Project, ThreadSource},
};
use moxen_ui::{Palette, Theme, controls::button, field, marks, tokens::type_};
use rune::{Color, El, ScrollSpec, col, el, row, text};

use crate::State;

use super::step_count;

/// The guide's own steps, in the order it walks them.
pub const STEPS: usize = 5;

/// The whole guide: one page a step, centred, only the page scrolling.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let step = s.experience.step.min(STEPS - 1);
    let page_w = 640f32.min(width - 48.);
    let mut page = col().key("onboarding").w(page_w).gap(18.);
    page = page.child(dots(step, t));
    page = page.child(
        text(step_title(step))
            .font(type_::GREETING)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    page = page.child(match step {
        0 => welcome(theme),
        1 => providers(s, theme),
        2 => project_step(s, theme),
        3 => language_step(theme),
        _ => done(theme),
    });
    page = page.child(footer(step, theme));
    col()
        .key("onboarding-page")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .fill(t.surface_canvas)
        .child(
            col()
                .w_full()
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(8.)
                .max_h(height)
                .child(col().w_full().items_center().px(24.).py(36.).child(page)),
        )
}

/// One step's own heading.
fn step_title(step: usize) -> &'static str {
    match step {
        0 => message("guide.welcome"),
        1 => message("guide.provider"),
        2 => message("guide.project"),
        3 => language::desktop("Language", "Idioma"),
        _ => message("guide.welcome"),
    }
}

/// The step dots, with the count beside them.
fn dots(step: usize, t: Palette) -> El {
    let mut out = row().key("onboarding-dots").w_full().items_center().gap(6.);
    for at in 0..STEPS {
        out = out.child(
            el().key(format!("onboarding-dot-{at}"))
                .size(8., 8.)
                .radius(4.)
                .fill(if at == step {
                    t.accent
                } else if at < step {
                    t.diff_add
                } else {
                    t.overlay_pressed
                }),
        );
    }
    out.child(
        text(step_count(step, STEPS))
            .font(type_::SMALL)
            .color(t.ink_3),
    )
}

/// The welcome's own words.
fn welcome(theme: Theme) -> El {
    let t = theme.palette();
    col()
        .key("onboarding-welcome")
        .w_full()
        .gap(10.)
        .child(
            text(language::desktop(
                "This guide walks the basics: who you work with, where you \
build, and the words you read. Everything can change later in settings.",
                "Esta guía repasa lo básico: con quién trabajas, dónde \
construyes y las palabras que lees. Todo puede cambiarse luego en los \
ajustes.",
            ))
            .font(type_::BODY)
            .color(t.ink_2)
            .w_full()
            .wrap(),
        )
        .child(
            text(message("guide.loginHint"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        )
}

/// The providers to sign in to, one card each with its mark.
fn providers(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let catalog = match s.experience.guide.catalog() {
        CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut list = col().key("onboarding-providers").w_full().gap(10.);
    if let Some(catalog) = catalog {
        for provider in &catalog.providers {
            let (state, color) = if provider.enabled {
                (message("guide.providerAdded"), t.diff_add)
            } else if provider.installed {
                (message("guide.cliDetected"), t.ink_2)
            } else {
                (message("guide.cliMissing"), t.ink_3)
            };
            let mut card = col()
                .key(format!("onboarding-provider-{}", provider.instance))
                .w_full()
                .gap(8.)
                .radius(10.)
                .fill(t.surface_raised)
                .px(14.)
                .py(12.);
            let mut head = row().w_full().items_center().gap(10.);
            head = head.child(mark_tile(&provider.driver, t));
            head = head.child(
                text(provider.name.trim())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
            head = head.child(
                row()
                    .h(20.)
                    .px(6.)
                    .items_center()
                    .radius(4.)
                    .fill(t.overlay_hover)
                    .child(text(state).font(type_::SMALL).color(color)),
            );
            card = card.child(head);
            if let Some(status) = &provider.status {
                card = card.child(
                    text(status.trim())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .wrap(),
                );
            }
            card = card.child(sign_in_button(&provider.driver, theme));
            list = list.child(card);
        }
    }
    list.child(
        text(message("guide.refreshProviders"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    )
}

/// The provider's mark, or its monogram.
fn mark_tile(driver: &str, t: Palette) -> El {
    if let Some(mark) = marks::mark(driver) {
        return el()
            .size(18., 18.)
            .center()
            .child(rune::icon(mark, 17.).color(marks::color(driver, t)));
    }
    let mono = marks::monogram(driver).unwrap_or(driver);
    el().size(18., 18.)
        .center()
        .radius(4.)
        .fill(t.overlay_hover)
        .child(text(mono).font(type_::MICRO).color(marks::color(driver, t)))
}

/// The sign-in button one provider offers, in the guide's own words
/// (their strings carry the terminal's own plus; the button draws one).
fn sign_in_button(driver: &str, theme: Theme) -> El {
    let t = theme.palette();
    let label = match driver {
        "claude" => message("guide.addClaude"),
        "chatgpt" => message("guide.signInChatGpt"),
        "opencode" => message("guide.enableOpencode"),
        "vibe" => message("guide.enableVibe"),
        "antigravity" | "agy" => message("guide.addAntigravity"),
        _ => return el(),
    };
    let label = label.trim_start_matches("+ ");
    field::link_button(&format!("onboarding-signin-{driver}"), label, t)
}

/// The project to build in, as radio cards.
fn project_step(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let projects = s.experience.guide.projects();
    let mut list = col().key("onboarding-projects").w_full().gap(8.);
    if projects.is_empty() {
        return list.child(
            text(message("guide.noProjectChoice"))
                .font(type_::UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    for project in &projects {
        let picked = s.experience.project.as_deref() == Some(project.id.as_str());
        list = list.child(project_card(project, picked, theme));
    }
    list
}

/// One project as a radio card.
fn project_card(project: &Project, picked: bool, theme: Theme) -> El {
    let t = theme.palette();
    let id = project.id.clone();
    row()
        .key(format!("onboarding-project-{}", project.id))
        .w_full()
        .items_center()
        .gap(10.)
        .radius(10.)
        .fill(if picked {
            t.accent_soft
        } else {
            t.surface_raised
        })
        .px(14.)
        .py(12.)
        .on_press(move |s: &mut State| s.experience.project = Some(id.clone()))
        .child(
            el().size(14., 14.)
                .radius(7.)
                .border_sides([1., 1., 1., 1.], t.line_2)
                .child(el().size(8., 8.).radius(4.).fill(if picked {
                    t.accent
                } else {
                    Color::TRANSPARENT
                }))
                .center(),
        )
        .child(
            text(project.title.trim())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(text(project.id.trim()).font(type_::CODE_UI).color(t.ink_3))
}

/// The language, as the two the catalogs carry.
fn language_step(theme: Theme) -> El {
    let t = theme.palette();
    let spanish = language::spanish();
    let mut row_el = row().key("onboarding-language").w_full().gap(8.);
    for (code, label) in [("en", "English"), ("es", "Español")] {
        let chosen = (code == "es") == spanish;
        row_el = row_el.child(
            button(
                row().h(32.).px(14.).items_center().radius(8.),
                &format!("onboarding-language-{code}"),
                label,
                t,
            )
            .checked(chosen)
            .fill(if chosen {
                t.surface_float
            } else {
                t.surface_sunk
            })
            .border_sides([1., 1., 1., 1.], t.line_1)
            .on_press(move |s: &mut State| {
                s.experience.guide.set_setting("ui.language", code);
                moxen_agent_data::language::apply(Some(code), None);
            })
            .child(
                text(label)
                    .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                    .color(if chosen { t.ink_1 } else { t.ink_2 }),
            ),
        );
    }
    row_el
}

/// The last step's own send-off.
fn done(theme: Theme) -> El {
    let t = theme.palette();
    col().key("onboarding-done").w_full().gap(8.).child(
        text(language::desktop(
            "Everything is in place. The guide can be walked again any \
time from settings.",
            "Todo está listo. La guía puede repetirse en cualquier \
momento desde los ajustes.",
        ))
        .font(type_::BODY)
        .color(t.ink_2)
        .w_full()
        .wrap(),
    )
}

/// The guide's footer: back on the left, the count's action on the right.
fn footer(step: usize, theme: Theme) -> El {
    let t = theme.palette();
    let last = step == STEPS - 1;
    let mut out = row()
        .key("onboarding-footer")
        .w_full()
        .items_center()
        .gap(8.);
    if step > 0 {
        out = out.child(
            field::secondary_button("onboarding-back", message("guide.back"), theme).on_press(
                |s: &mut State| {
                    s.experience.step = s.experience.step.saturating_sub(1);
                },
            ),
        );
    }
    out = out.child(el().grow(1.));
    out.child(
        field::primary_button(
            "onboarding-next",
            if last {
                message("guide.finish")
            } else {
                message("guide.next")
            },
            t,
        )
        .on_press(move |s: &mut State| {
            if last {
                // The server keeps the completion; the page closes.
                s.experience.guide.update_experience(serde_json::json!({
                    "onboardingCompleted": true
                }));
                s.experience.onboarding_open = false;
            } else {
                s.experience.step += 1;
            }
        }),
    )
}
