//! The approval dock: a permission request pinned above the composer, where
//! the command being approved is always next to the buttons that answer it.
//!
//! A request is answered by pressing one of its buttons and in no other way:
//! Escape closes overlays, never a permission, and a dock that scrolled off
//! screen still waits. The prototype's keyboard shortcuts (Enter, Option+Enter)
//! would only be safe with an explicit focus inside the dock, which the
//! agreement below does not do yet.

use moxen_agent_data::model::Permission;
use moxen_ui::{
    Theme, controls,
    tokens::{radius, type_},
};
use rune::{El, TextStyle, col, el, icon, row, text};

use crate::state::State;

use super::blocks::Decision;
use super::words;

/// Lines of a long command the box shows before it offers the rest.
const LINES: usize = 6;

/// The dock, when a request waits or one was just answered here. A question
/// takes the slot first: it blocks the agent just as hard, and the TUI shows
/// it in the same place.
pub fn dock(s: &State, theme: Theme, column: f32) -> Option<El> {
    if s.thread.asking() {
        return super::question::dock(s, theme, column);
    }
    let permission = s.thread.fixture.permissions.first()?;
    Some(match s.thread.decision {
        Some(decision) => answered(theme, decision, column),
        None => request(s, theme, permission, column),
    })
}

/// A waiting request: what asks, the command, why, and the three answers.
fn request(s: &State, theme: Theme, permission: &Permission, column: f32) -> El {
    let t = theme.palette();
    let command = permission.detail.clone().unwrap_or_default();
    let lines: Vec<&str> = command.lines().collect();
    let full = s.thread.is_full(APPROVAL);
    let shown = if full {
        lines.len()
    } else {
        lines.len().min(LINES)
    };
    let hidden = lines.len().saturating_sub(shown);
    let title = if permission.tool.eq_ignore_ascii_case("bash") {
        words::run_this_command().to_string()
    } else {
        words::allow_tool(&permission.tool)
    };
    let boxed = col()
        .w_full()
        .max_h(96.)
        .radius(radius::MD)
        .fill(t.surface_sunk)
        .border(1., t.line_1)
        .clip_rounded(radius::MD)
        .padding(8.)
        .px(12.)
        .child(
            row()
                .w_full()
                .items_start()
                .child(text("$ ").font(type_::CODE).color(t.ink_3).shrink())
                .child(
                    text(lines[..shown].join("\n"))
                        .font(type_::CODE)
                        .color(t.ink_1)
                        .selectable(true)
                        .wrap_anywhere(),
                ),
        );
    let head = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(icon(&crate::glyphs::SHIELD, 14.).color(t.state_wait_ink))
        .child(
            text(&title)
                .font(TextStyle {
                    weight: 600.,
                    ..type_::UI
                })
                .color(t.ink_1),
        )
        .child(el().grow(1.))
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(text(words::supervised()).font(type_::SMALL).color(t.ink_3))
                .child(text("·").font(type_::SMALL).color(t.ink_3))
                .child(
                    text(words::asked_ago(&asked(permission)))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
        );
    let mut card = col()
        .key("approval")
        .w_full()
        .max_w(column)
        .radius(radius::LG)
        .fill(if matches!(theme, Theme::Light) {
            t.surface_panel
        } else {
            t.surface_raised
        })
        .border(1., t.state_wait_line)
        .padding(12.)
        .pb(10.)
        .gap(8.)
        .role("group")
        .label(&title)
        .child(head.px(2.))
        .child(boxed.my(2.));
    if hidden > 0 || full {
        card = card.child(
            controls::button(
                row().h(20.).px(2.).items_center(),
                "approval-command",
                words::collapse(),
                t,
            )
            .radius(radius::XS)
            .hover_fill(t.overlay_hover)
            .self_start()
            .on_press(|s: &mut State| {
                if s.thread.is_full(APPROVAL) {
                    s.thread.release(APPROVAL);
                } else {
                    s.thread.show_all(APPROVAL);
                }
            })
            .child(
                text(if full {
                    words::collapse().to_string()
                } else {
                    words::show_all(lines.len())
                })
                .font(type_::SMALL)
                .color(t.accent_ink),
            ),
        );
    }
    if let Some(why) = permission.description.clone().filter(|why| !why.is_empty()) {
        card = card.child(row().w_full().px(2.).child(super::markdown::inline(
            &why,
            theme,
            column - 28.,
        )));
    }
    card.child(
        row()
            .w_full()
            .items_center()
            .justify_end()
            .gap(6.)
            .child(ghost(theme, Decision::Deny, "deny"))
            .child(
                controls::button(
                    row().h(30.).px(12.).items_center(),
                    "allow-session",
                    words::allow_session(),
                    t,
                )
                .radius(radius::SM)
                .fill(t.surface_raised_2)
                .border(1., t.line_2)
                .hover_fill(t.surface_raised)
                .on_press(|s: &mut State| {
                    s.thread
                        .answer_permission(s.source.server_mut(), Decision::Session);
                })
                .child(
                    text(words::allow_session())
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                ),
            )
            .child(
                controls::button(
                    row().h(30.).px(12.).items_center(),
                    "allow-once",
                    words::allow_once(),
                    t,
                )
                .radius(radius::SM)
                .fill(t.surface_inverse)
                .hover_fill(t.surface_inverse)
                .press_fill(t.surface_inverse)
                .on_press(|s: &mut State| {
                    s.thread
                        .answer_permission(s.source.server_mut(), Decision::Once);
                })
                .child(
                    text(words::allow_once())
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_inverse),
                ),
            ),
    )
}

/// A request answered on this screen: the dock keeps its answer until the
/// server settles it, so the person sees what they chose.
fn answered(theme: Theme, decision: Decision, column: f32) -> El {
    let t = theme.palette();
    let (glyph, ink, line) = match decision {
        Decision::Deny => (&crate::glyphs::SHIELD, t.ink_2, t.line_1),
        _ => (&moxen_ui::icons::CHECK, t.diff_add, t.line_1),
    };
    row()
        .key("approval-answered")
        .w_full()
        .max_w(column)
        .h(38.)
        .px(12.)
        .items_center()
        .gap(8.)
        .radius(radius::LG)
        .fill(t.overlay_hover)
        .border(1., line)
        .role("status")
        .child(icon(glyph, 14.).color(ink))
        .child(
            text(match decision {
                Decision::Deny => words::denied().to_string(),
                other => words::approved(other.label()),
            })
            .font(type_::UI)
            .color(t.ink_2),
        )
        .child(el().grow(1.))
        .child(text(decision.label()).font(type_::SMALL).color(t.ink_3))
}

fn ghost(theme: Theme, decision: Decision, key: &'static str) -> El {
    let t = theme.palette();
    controls::button(
        row().h(30.).px(10.).items_center(),
        key,
        decision.label(),
        t,
    )
    .radius(radius::SM)
    .hover_fill(t.overlay_hover)
    .on_press(move |s: &mut State| {
        s.thread.answer_permission(s.source.server_mut(), decision);
    })
    .child(text(decision.label()).font(type_::UI).color(t.ink_2))
}

/// How long the request has waited, in the dock's compact words. A request
/// with no instant of its own says nothing rather than guessing.
fn asked(permission: &Permission) -> String {
    let now = jiff::Timestamp::now().as_millisecond();
    permission
        .asked_at
        .as_deref()
        .and_then(|iso| moxen_agent_data::pending::asked(iso, now))
        .unwrap_or_default()
}

/// The dock's collapse state shares the transcript's opened-step keys.
const APPROVAL: &str = "approval-command";
