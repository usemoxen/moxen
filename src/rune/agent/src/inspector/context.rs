//! The Context tab: the context window's meter with its category split, the
//! compaction line, the cost, and the provider's plan windows — from the
//! thread's context answer and the usage protection the server reports.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadId,
};
use moxen_ui::{Theme, tokens::type_};
use rune::{El, col, el, row, text};

use moxen_agent_data::model::ThreadSource;

use crate::State;

use super::heading;

/// A token count as the TUI writes it: 663000 reads "663K".
fn tokens(count: i64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.)
    } else if count >= 1_000 {
        format!("{}K", count / 1_000)
    } else {
        count.to_string()
    }
}

/// How long until a reset time, in the TUI's own words.
fn until(iso: &str) -> String {
    let (Ok(target), now) = (
        iso.trim().parse::<jiff::Timestamp>(),
        jiff::Timestamp::now(),
    ) else {
        return String::new();
    };
    let seconds = (target.as_millisecond() - now.as_millisecond()).max(0) / 1000;
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let minutes = (seconds % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// The category colours, in the palette's own context tokens, in order.
fn category_color(at: usize, t: moxen_ui::Palette) -> rune::Color {
    match at {
        0 => t.ctx_messages,
        1 => t.ctx_tools,
        2 => t.ctx_system,
        3 => t.ctx_mcp,
        4 => t.ctx_skills,
        5 => t.ctx_memory,
        6 => t.ctx_mcp_ins,
        _ => t.ctx_buffer,
    }
}

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let Some(context) = s.inspector.source.context(id) else {
        return super::tasks::empty(theme);
    };
    let mut out = col().key("inspector-context").w_full().gap(12.);
    if let Some(breakdown) = context.breakdown.as_ref() {
        // The headline figure: how full the window is, live or last reading.
        let percent = breakdown
            .max
            .filter(|max| *max > 0)
            .map(|max| (breakdown.used as f64 / max as f64) * 100.);
        let mut head = row().w_full().items_center().gap(6.);
        head = head.child(
            text(tokens(breakdown.used))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        );
        if let (Some(max), Some(percent)) = (breakdown.max, percent) {
            head = head.child(
                text(language::fill(
                    "side.ofMax",
                    &[
                        ("{max}", &tokens(max)),
                        ("{percent}", &format!("{}", percent.round() as i64)),
                    ],
                ))
                .font(type_::SMALL)
                .color(t.ink_3),
            );
        }
        head = head.child(el().grow(1.)).child(
            text(if context.live {
                language::desktop("live", "live")
            } else {
                message("side.last_reading_d532")
            })
            .font(type_::SMALL)
            .color(t.ink_3),
        );
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading(
                    "context-usage",
                    message("side.context_usage_5621"),
                    None,
                    t,
                ))
                .child(head),
        );
        // The window as one stacked bar: each category its own colour, with
        // the auto-compact threshold marked where the server puts it.
        if breakdown.max.filter(|max| *max > 0).is_some() {
            let width: f32 = 356.;
            let max = breakdown.max.unwrap_or(1) as f32;
            let mut bar = row().w_full().h(8.).radius(4.).fill(t.overlay_pressed);
            for (index, category) in breakdown.categories.iter().enumerate() {
                let cells = (width * category.tokens as f32 / max).round();
                if cells > 0. {
                    bar = bar.child(el().h(8.).w(cells).fill(category_color(index, t)));
                }
            }
            if let Some(threshold) = breakdown.threshold.filter(|value| *value > 0) {
                let x = (width * threshold as f32 / max).min(width - 2.);
                bar = bar.child(
                    el().key("context-threshold")
                        .absolute(x, 0.)
                        .w(2.)
                        .h(8.)
                        .radius(1.)
                        .fill(t.state_wait),
                );
            }
            out = out.child(bar);
        }
        // The categories, each with its own colour and its share.
        if !breakdown.categories.is_empty() {
            let mut list = col().w_full().gap(4.);
            for (index, category) in breakdown.categories.iter().enumerate() {
                list = list.child(
                    row()
                        .key(format!(
                            "context-category-{}",
                            category.name.replace(' ', "-")
                        ))
                        .w_full()
                        .items_center()
                        .gap(8.)
                        .child(el().size(8., 8.).radius(2.).fill(category_color(index, t)))
                        .child(
                            text(category.name.trim())
                                .font(type_::UI)
                                .color(t.ink_2)
                                .grow(1.)
                                .min_w(0.)
                                .wrap(),
                        )
                        .child(
                            text(tokens(category.tokens))
                                .font(type_::SMALL)
                                .color(t.ink_3),
                        ),
                );
            }
            out = out.child(
                col()
                    .w_full()
                    .gap(6.)
                    .child(heading(
                        "context-categories",
                        message("side.usage_by_category_5014"),
                        None,
                        t,
                    ))
                    .child(list),
            );
        }
        // The compaction line: what the server says it will do, and the
        // button that asks for it now.
        if let Some(threshold) = breakdown.threshold.filter(|value| *value > 0) {
            let line = language::fill("side.autoCompactsAt", &[("{at}", &tokens(threshold))]);
            out = out.child(
                row()
                    .key("context-compaction")
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .px(10.)
                    .py(8.)
                    .radius(6.)
                    .fill(t.surface_sunk)
                    .child(
                        text(line.trim())
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .grow(1.)
                            .min_w(0.)
                            .wrap(),
                    )
                    .child(
                        moxen_ui::controls::button(
                            row().h(24.).px(8.).items_center().radius(6.),
                            "context-compact",
                            language::desktop("Compact now", "Compactar ya"),
                            t,
                        )
                        .fill(t.surface_raised_2)
                        // The `/compact` maintenance turn: the thread's own
                        // source carries it, and reads its rows back.
                        .on_press(move |s: &mut State| s.inspector.source.compact(id))
                        .child(
                            text(language::desktop("Compact now", "Compactar ya"))
                                .font(type_::SMALL)
                                .color(t.ink_1),
                        ),
                    ),
            );
        }
        // The cost of the thread's turns.
        if let Some(cost) = context.cost.as_ref().filter(|cost| cost.total.is_some()) {
            out = out.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(text(message("side.cost")).font(type_::UI).color(t.ink_2))
                    .child(el().grow(1.))
                    .child(
                        text(format!("${:.2}", cost.total.unwrap_or_default()))
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    ),
            );
        }
    }
    // The plan windows: what protection says is left, per provider.
    if let Some(protection) = s.inspector.source.protection()
        && !protection.forecasts.is_empty()
    {
        let mut list = col().w_full().gap(8.);
        for forecast in &protection.forecasts {
            let percent = (forecast.used_percent.clamp(0., 100.) / 100.).min(1.);
            let high = forecast.used_percent > 55.;
            list = list.child(
                col()
                    .key(format!("context-plan-{}", forecast.label.replace(' ', "-")))
                    .w_full()
                    .gap(4.)
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.)
                            .child(
                                text(forecast.label.trim())
                                    .font(type_::UI)
                                    .color(t.ink_2)
                                    .grow(1.)
                                    .min_w(0.)
                                    .wrap(),
                            )
                            .child(
                                text(format!("{}%", forecast.used_percent.round()))
                                    .font(type_::SMALL)
                                    .color(if high { t.state_wait_ink } else { t.ink_3 }),
                            )
                            .children(forecast.resets_at.as_deref().map(|reset| {
                                text(format!("· {}", until(reset)))
                                    .font(type_::SMALL)
                                    .color(t.ink_3)
                            })),
                    )
                    .child(
                        row()
                            .w_full()
                            .h(4.)
                            .radius(2.)
                            .fill(t.overlay_pressed)
                            .child(
                                el().h(4.)
                                    .w((356f32 * percent as f32).min(356.))
                                    .radius(2.)
                                    .fill(if high { t.state_wait } else { t.accent }),
                            ),
                    ),
            );
        }
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(heading(
                    "context-plans",
                    message("side.plan_usage_48f7"),
                    None,
                    t,
                ))
                .child(list),
        );
    }
    out
}
