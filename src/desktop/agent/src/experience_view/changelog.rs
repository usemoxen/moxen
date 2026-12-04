//! The release notes: every release the server has published, its
//! highlights and sections rendered through the kit's Markdown, the
//! unread ones marked.

use moxen_agent_data::{
    experience::{self, list},
    language::{self, message},
    model::ThreadSource,
};
use moxen_ui::{Theme, controls::button, tokens::type_};
use rune::{Color, El, ScrollSpec, col, el, row, text};

use crate::State;

/// The whole overlay: a scrim, and the modal over it.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let modal_w = 640f32.min(width - 48.);
    let modal_h = (height * 0.85).clamp(320., 640.);
    let modal_x = ((width - modal_w) / 2.).max(0.);
    let modal_y = ((height - modal_h) / 2.).max(0.);
    let releases = s
        .experience
        .guide
        .experience()
        .and_then(|answer| match &*answer {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let mut body = col().key("changelog-body").w_full().gap(16.);
    if let Some(releases) = &releases {
        for release in experience::list(releases, "releases") {
            let version = experience::string(release, "version");
            let unread = !experience::seen(releases, version);
            let mut head = row().w_full().items_center().gap(8.);
            head = head.child(
                text(format!("Moxen {version}"))
                    .font(type_::TITLE)
                    .color(t.ink_1)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
            if unread {
                head = head.child(
                    row()
                        .h(20.)
                        .px(6.)
                        .items_center()
                        .radius(4.)
                        .fill(t.accent_soft)
                        .child(
                            text(language::desktop("New", "Nuevo"))
                                .font(type_::SMALL)
                                .color(t.accent_ink),
                        ),
                );
            }
            body = body.child(head);
            body = body.child(release_markdown(release, theme));
        }
    }
    if releases.is_none() {
        body = body.child(
            text(message("guide.unavailable"))
                .font(type_::UI)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    let modal = moxen_ui::tokens::Elevation::Modal.apply(
        col()
            .key("changelog-modal")
            .role("dialog")
            .label(language::desktop("What's new", "Novedades"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| s.experience.changelog_open = false)
            .child(
                row()
                    .key("changelog-head")
                    .w_full()
                    .h(52.)
                    .items_center()
                    .px(20.)
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(
                        text(language::desktop("What's new", "Novedades"))
                            .font(type_::TITLE)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        button(
                            row().size(28., 28.).center(),
                            "changelog-close",
                            language::desktop("Close", "Cerrar"),
                            t,
                        )
                        .fill(Color::TRANSPARENT)
                        .on_press(|s: &mut State| s.experience.changelog_open = false)
                        .child(rune::icon(&moxen_ui::icons::CLOSE, 14.).color(t.ink_2)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .scroll_edge_fade(8.)
                    .child(col().w_full().px(20.).py(16.).gap(16.).child(body)),
            ),
        theme,
    );
    let scrim = el()
        .key("changelog-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.experience.changelog_open = false);
    el().key("changelog-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// One release as Markdown: its title, its highlights and its sections,
/// in the language the catalogs read.
fn release_markdown(release: &serde_json::Value, theme: Theme) -> El {
    let spanish = language::spanish();
    let words = |value: &serde_json::Value, key: &str| -> String {
        let entry = &value[key];
        let picked = if spanish {
            entry["es"].as_str().or_else(|| entry["en"].as_str())
        } else {
            entry["en"].as_str().or_else(|| entry["es"].as_str())
        };
        picked.unwrap_or_default().to_string()
    };
    let mut markdown = String::new();
    let title = words(release, "title");
    if !title.is_empty() {
        markdown.push_str(&format!("## {title}\n\n"));
    }
    for highlight in list(release, "highlights") {
        let head = words(highlight, "title");
        let body = words(highlight, "body");
        if !head.is_empty() {
            markdown.push_str(&format!("**{head}**\n\n"));
        }
        if !body.is_empty() {
            markdown.push_str(&format!("{body}\n\n"));
        }
    }
    for section in list(release, "sections") {
        let head = words(section, "title");
        if !head.is_empty() {
            markdown.push_str(&format!("### {head}\n\n"));
        }
        for entry in list(section, "entries") {
            let line = if spanish {
                entry["es"].as_str().unwrap_or_default()
            } else {
                entry["en"].as_str().unwrap_or_default()
            };
            if !line.is_empty() {
                markdown.push_str(&format!("- {line}\n"));
            }
        }
        markdown.push('\n');
    }
    col()
        .key("changelog-release")
        .w_full()
        .radius(8.)
        .fill(theme.palette().surface_panel)
        .border_sides([1., 1., 1., 1.], theme.palette().line_1)
        .px(14.)
        .py(12.)
        .child(rune_kit::Markdown::new(markdown).build(&moxen_ui::kit::kit(theme)))
}
