//! The update flow: the modal that says where Moxen's own update stands
//! — available, running, failed or busy — with the actions the
//! experience module's own rules allow.

use moxen_agent_data::{
    experience::{self, Update},
    language::{self, message},
    model::ThreadSource,
};
use moxen_ui::{Theme, controls::button, field, tokens::type_};
use rune::{Color, El, col, el, row, text};

use crate::State;

/// The whole overlay: a scrim, and the modal over it.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let modal_w = 560f32.min(width - 48.);
    let modal_h = (height * 0.7).clamp(280., 480.);
    let modal_x = ((width - modal_w) / 2.).max(0.);
    let modal_y = ((height - modal_h) / 2.).max(0.);
    let updates = s
        .experience
        .update
        .updates()
        .and_then(|answer| match &*answer {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let current = updates
        .as_ref()
        .and_then(|state| state.current.clone())
        .unwrap_or_default();
    let latest = updates
        .as_ref()
        .and_then(|state| state.latest.clone())
        .unwrap_or_default();
    let updatable = updates.as_ref().is_some_and(|state| state.updatable);
    let install_kind = updates
        .as_ref()
        .and_then(|state| state.install_kind.clone());
    // The state the stills ask for; the mock's own answer otherwise.
    let running = s.experience.update.app_update();
    let asked = match s.experience.update_state.as_deref() {
        Some("available") => None,
        Some("failed") => Some(Update::Failed {
            code: "BROKEN".into(),
            message: "The download stopped halfway.".into(),
            rollback: false,
        }),
        Some("busy") => Some(Update::Failed {
            code: "SELF_UPDATE_BUSY".into(),
            message: "Another update is running.".into(),
            rollback: false,
        }),
        _ => running.clone(),
    };
    let rollback = matches!(&asked, Some(Update::Finished { rollback, .. }) if *rollback);
    let available = !latest.is_empty();
    let can_install = experience::can_update(
        false,
        install_kind.as_deref(),
        updatable,
        available,
        asked.as_ref(),
        rollback,
    );
    let mut body = col().key("update-body").w_full().gap(12.);
    // Where this Moxen stands: the installed and the available release.
    body = body.child(fact(message("update.installed"), &current, t));
    if available {
        body = body.child(fact(message("update.available"), &latest, t));
    }
    // The state's own words and actions.
    match &asked {
        Some(Update::Running { progress, .. }) => {
            let stage = progress
                .get("stage")
                .and_then(|value| value.as_str())
                .unwrap_or("checking");
            let stage_label = message(match stage {
                "downloading" => "update.stage.downloading",
                "verifying" => "update.stage.verifying",
                "unpacking" => "update.stage.unpacking",
                "testing" => "update.stage.testing",
                "switching" => "update.stage.switching",
                "done" => "update.stage.done",
                _ => "update.stage.checking",
            });
            let mut line = row().w_full().items_center().gap(8.);
            line = line.child(
                text(message("update.running"))
                    .font(type_::UI)
                    .color(t.ink_1)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
            line = line.child(text(stage_label).font(type_::SMALL).color(t.state_run));
            body = body.child(line);
            if let (Some(bytes), Some(total)) = (
                progress.get("bytes").and_then(|v| v.as_f64()),
                progress.get("total").and_then(|v| v.as_f64()),
            ) && total > 0.
            {
                let share = ((bytes / total).clamp(0., 1.) * 100.) as f32;
                body = body.child(
                    row()
                        .key("update-progress")
                        .w_full()
                        .h(4.)
                        .radius(2.)
                        .fill(t.overlay_pressed)
                        .child(el().h(4.).w(share.min(100.)).radius(2.).fill(t.state_run)),
                );
            }
            body = body.child(note(message("update.keepsGoing"), t));
        }
        Some(Update::Failed { code, message, .. }) => {
            // A busy server says so in the catalog's own words; any other
            // failure shows the server's message.
            let words = if code == "SELF_UPDATE_BUSY" {
                language::fill("update.already", &[("{name}", "Moxen")])
            } else {
                message.clone()
            };
            body = body.child(field::inline_notice("update-failed", &words, true, t));
        }
        Some(Update::Finished { result, .. }) => {
            let version = result
                .get("version")
                .and_then(|value| value.as_str())
                .unwrap_or(" ");
            body = body.child(
                text(language::fill(
                    "update.installedNow",
                    &[("{version}", version)],
                ))
                .font(type_::UI)
                .color(t.ink_1)
                .w_full()
                .wrap(),
            );
        }
        Some(Update::Lost) => {
            body = body.child(note(message("update.unknownReason"), t));
        }
        None => {
            body = body.child(
                text(message("update.availableNow"))
                    .font(type_::UI)
                    .color(t.ink_1)
                    .w_full()
                    .wrap(),
            );
            body = body.child(note(message("update.beforeInstall"), t));
        }
    }
    // The actions the experience rules allow.
    let mut tools = row().w_full().items_center().gap(8.);
    if can_install {
        let label = language::fill("update.install", &[("{version}", latest.as_str())]);
        let label = label.trim_end_matches(" (u)");
        tools = tools
            .child(field::primary_button("update-install", label, t).on_press(|_s: &mut State| {}));
    }
    if rollback {
        tools = tools.child(
            field::secondary_button("update-rollback", message("update.rollback"), theme)
                .on_press(|_s: &mut State| {}),
        );
    }
    tools = tools.child(el().grow(1.));
    tools = tools.child(
        button(
            row().h(28.).px(12.).items_center().radius(8.),
            "update-close",
            message("update.close"),
            t,
        )
        .fill(Color::TRANSPARENT)
        .on_press(|s: &mut State| s.experience.update_open = false)
        .child(
            text(message("update.closeKeepsGoing").trim_end_matches(" (esc)"))
                .font(type_::UI)
                .color(t.ink_2),
        ),
    );
    body = body.child(tools);
    let modal = moxen_ui::tokens::Elevation::Modal.apply(
        col()
            .key("update-modal")
            .role("dialog")
            .label(message("update.title"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| s.experience.update_open = false)
            .child(
                row()
                    .key("update-head")
                    .w_full()
                    .h(52.)
                    .items_center()
                    .px(20.)
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(
                        text(message("update.title"))
                            .font(type_::TITLE)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        button(
                            row().size(28., 28.).center(),
                            "update-close-x",
                            message("update.close"),
                            t,
                        )
                        .fill(Color::TRANSPARENT)
                        .on_press(|s: &mut State| s.experience.update_open = false)
                        .child(rune::icon(&moxen_ui::icons::CLOSE, 14.).color(t.ink_2)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .child(col().w_full().px(20.).py(16.).gap(12.).child(body)),
            ),
        theme,
    );
    let scrim = el()
        .key("update-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.experience.update_open = false);
    el().key("update-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// One fact row: the label and its value.
fn fact(label: &str, value: &str, t: moxen_ui::Palette) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(text(label).font(type_::SMALL).color(t.ink_3).w(96.).wrap())
        .child(
            text(value)
                .font(type_::UI)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
}

/// A quiet note line.
fn note(body: &str, t: moxen_ui::Palette) -> El {
    text(body).font(type_::SMALL).color(t.ink_3).w_full().wrap()
}
