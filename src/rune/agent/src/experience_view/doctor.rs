//! The doctor: the server's own diagnosis — node, git, the providers,
//! the store, auth — with state colours, and the records that need
//! attention, each with the fix the experience module offers.

use moxen_agent_data::{
    experience::Record,
    language::{self, message},
    model::ThreadSource,
};
use moxen_ui::{Theme, controls::button, field, tokens::type_};
use rune::{Color, El, ScrollSpec, col, el, row, text};

use crate::State;

/// The whole overlay: a scrim, and the modal over it.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let modal_w = 640f32.min(width - 48.);
    let modal_h = (height * 0.85).clamp(320., 640.);
    let modal_x = ((width - modal_w) / 2.).max(0.);
    let modal_y = ((height - modal_h) / 2.).max(0.);
    let diagnosis = s
        .experience
        .doctor
        .diagnosis()
        .and_then(|answer| match &*answer {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let records = s.experience.doctor.records();
    let mut body = col().key("doctor-body").w_full().gap(16.);
    // The checks the server ran, one row each.
    if let Some(diagnosis) = &diagnosis {
        let mut checks = col().w_full().gap(4.);
        checks = checks_child(checks, "Node", &diagnosis["node"], t);
        checks = checks_child(checks, "Git", &diagnosis["git"], t);
        if let Some(providers) = diagnosis["providers"].as_object() {
            for (name, check) in providers {
                checks = checks_child(checks, name, check, t);
            }
        }
        checks = checks_child(checks, "Store", &diagnosis["store"], t);
        checks = checks_child(checks, "Auth", &diagnosis["auth"], t);
        body = body.child(section(
            language::desktop("Checks", "Comprobaciones"),
            checks,
            t,
        ));
    }
    // The records that need attention, with their fixes.
    if !records.is_empty() {
        let title = language::plural("problems.title.one", "problems.title.other", records.len());
        let mut list = col().w_full().gap(8.);
        for record in &records {
            list = list.child(record_card(record, theme));
        }
        body = body.child(section(&title, list, t));
    }
    if diagnosis.is_none() && records.is_empty() {
        body = body.child(
            text(language::desktop(
                "Nothing needs attention.",
                "Nada necesita atención.",
            ))
            .font(type_::UI)
            .color(t.ink_3)
            .w_full()
            .wrap(),
        );
    }
    let modal = moxen_ui::tokens::Elevation::Modal.apply(
        col()
            .key("doctor-modal")
            .role("dialog")
            .label(language::desktop("Doctor", "Doctor"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| s.experience.doctor_open = false)
            .child(
                row()
                    .key("doctor-head")
                    .w_full()
                    .h(52.)
                    .items_center()
                    .px(20.)
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(
                        text(language::desktop("Doctor", "Doctor"))
                            .font(type_::TITLE)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        button(
                            row().size(28., 28.).center(),
                            "doctor-close",
                            language::desktop("Close", "Cerrar"),
                            t,
                        )
                        .fill(Color::TRANSPARENT)
                        .on_press(|s: &mut State| s.experience.doctor_open = false)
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
        .key("doctor-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.experience.doctor_open = false);
    el().key("doctor-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// One check row: the state dot, the name, and the server's own words.
fn checks_child(mut list: El, name: &str, check: &serde_json::Value, t: moxen_ui::Palette) -> El {
    let ok = check["ok"].as_bool().unwrap_or(false);
    let detail = check["version"]
        .as_str()
        .map(str::to_string)
        .or_else(|| check["login"].as_str().map(str::to_string))
        .or_else(|| check["path"].as_str().map(str::to_string))
        .or_else(|| check["message"].as_str().map(str::to_string))
        .unwrap_or_default();
    let color = if ok { t.diff_add } else { t.state_fail };
    list = list.child(
        row()
            .key(format!("doctor-check-{name}"))
            .w_full()
            .items_center()
            .gap(8.)
            .py(4.)
            .child(el().size(8., 8.).radius(4.).fill(color))
            .child(
                text(language::capitalized(name))
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .w(96.)
                    .wrap(),
            )
            .child(
                text(detail.trim())
                    .font(type_::UI)
                    .color(if detail.is_empty() { t.ink_3 } else { t.ink_2 })
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .child(if ok {
                text(language::desktop("ok", "ok"))
                    .font(type_::SMALL)
                    .color(t.ink_3)
            } else {
                text(language::desktop("needs a fix", "necesita arreglo"))
                    .font(type_::SMALL)
                    .color(t.state_fail_ink)
            }),
    );
    list
}

/// One record that needs attention, with its fix.
fn record_card(record: &Record, theme: Theme) -> El {
    let t = theme.palette();
    let mut card = col()
        .key(format!("doctor-record-{}", record.key))
        .w_full()
        .gap(8.)
        .radius(10.)
        .fill(t.surface_raised)
        .px(14.)
        .py(12.);
    card = card.child(
        text(record.message.trim())
            .font(type_::UI)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    let mut row_el = row().w_full().items_center().gap(8.);
    row_el = row_el.child(
        text(record.location.trim())
            .font(type_::CODE_UI)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    if let Some(fix) = &record.fix {
        let fix = fix.clone();
        row_el = row_el.child(
            field::danger_button(
                &format!("doctor-fix-{}", record.key),
                message(fix.label()),
                t,
            )
            .on_press(move |s: &mut State| {
                s.experience.doctor.fix_record(fix.clone());
            }),
        );
    }
    card.child(row_el)
}

/// A titled section of the doctor's body.
fn section(title: &str, list: El, t: moxen_ui::Palette) -> El {
    col()
        .w_full()
        .gap(8.)
        .child(text(title).font(type_::SMALL).color(t.ink_3).pl(4.))
        .child(list)
}
