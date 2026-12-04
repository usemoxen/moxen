//! The Context tab: the context window's meter with its category split, the
//! compaction line, the cost, and the provider's plan windows — from the
//! thread's context answer and the usage protection the server reports.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadId,
};
use moxen_ui::{Theme, tokens::type_};
use rune::{El, col, el, row, text};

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

/// The window's own reading: the live breakdown where the server answered
/// one, the thread's recorded snapshot where it did not. A window opened on a
/// live thread has only the snapshot until the breakdown is asked for, and the
/// status line draws the snapshot too — so the tab and the foot of the screen
/// read one reading, never two.
struct Window {
    used: i64,
    max: Option<i64>,
    threshold: Option<i64>,
    cost: Option<f64>,
    live: bool,
    /// Only a live breakdown splits the window; a snapshot totals it.
    categories: Vec<moxen_agent_data::usage::Category>,
}

impl Window {
    fn of(
        context: Option<&moxen_agent_data::usage::ContextData>,
        usage: Option<&moxen_agent_data::usage::SnapshotUsage>,
    ) -> Option<Self> {
        let breakdown = context.and_then(|context| context.breakdown.as_ref());
        Some(Self {
            used: breakdown
                .map(|breakdown| breakdown.used)
                .or_else(|| usage.map(|usage| usage.used))?,
            max: breakdown
                .and_then(|breakdown| breakdown.max)
                .or_else(|| usage.and_then(|usage| usage.max)),
            threshold: breakdown
                .and_then(|breakdown| breakdown.threshold)
                .or_else(|| usage.and_then(|usage| usage.threshold)),
            cost: breakdown
                .and_then(|breakdown| breakdown.cost)
                .or_else(|| usage.and_then(|usage| usage.cost)),
            live: breakdown.is_some() && context.is_some_and(|context| context.live),
            categories: breakdown
                .map(|breakdown| breakdown.categories.clone())
                .unwrap_or_default(),
        })
    }
}

/// How full the window is, as the tab's label carries it: the one reading the
/// tab itself draws, so the strip and the body never disagree.
pub(crate) fn share(s: &State, id: ThreadId) -> Option<i64> {
    let context = s.source.server().context(id);
    let usage = s.source.server().snapshot_usage(id);
    let window = Window::of(context.as_deref(), usage.as_ref())?;
    let max = window.max.filter(|max| *max > 0)?;
    Some((window.used as f64 / max as f64 * 100.).round() as i64)
}

pub fn view(s: &State, theme: Theme, id: ThreadId) -> El {
    let t = theme.palette();
    let context = s.source.server().context(id);
    let usage = s.source.server().snapshot_usage(id);
    let Some(window) = Window::of(context.as_deref(), usage.as_ref()) else {
        return super::tasks::empty(theme);
    };
    let mut out = col().key("inspector-context").w_full().gap(12.);
    {
        // The headline figure: how full the window is, live or last reading.
        let percent = window
            .max
            .filter(|max| *max > 0)
            .map(|max| (window.used as f64 / max as f64) * 100.);
        let mut head = row().w_full().items_center().gap(6.);
        head = head.child(
            text(tokens(window.used))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        );
        match (window.max, percent) {
            (Some(max), Some(percent)) => {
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
            _ => {
                head = head.child(
                    text(message("side.tokens_in_context_be58").trim())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                );
            }
        }
        head = head.child(el().grow(1.)).child(
            text(if window.live {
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
        // the auto-compact threshold marked where the server puts it. A
        // reading that totals the window without splitting it fills the bar
        // as one.
        if let Some(max) = window.max.filter(|max| *max > 0) {
            let width: f32 = 356.;
            let scale = max as f32;
            let mut bar = row()
                .key("context-bar")
                .w_full()
                .h(8.)
                .radius(4.)
                .fill(t.overlay_pressed);
            if window.categories.is_empty() {
                let cells = (width * window.used as f32 / scale).clamp(0., width);
                if cells > 0. {
                    bar = bar.child(
                        el().key("context-bar-used")
                            .h(8.)
                            .w(cells)
                            .fill(t.ctx_messages),
                    );
                }
            }
            for (index, category) in window.categories.iter().enumerate() {
                let cells = (width * category.tokens as f32 / scale).round();
                if cells > 0. {
                    bar = bar.child(el().h(8.).w(cells).fill(category_color(index, t)));
                }
            }
            if let Some(threshold) = window.threshold.filter(|value| *value > 0) {
                let x = (width * threshold as f32 / scale).min(width - 2.);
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
        if !window.categories.is_empty() {
            let mut list = col().w_full().gap(4.);
            for (index, category) in window.categories.iter().enumerate() {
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
        if let Some(threshold) = window.threshold.filter(|value| *value > 0) {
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
                        .on_press(move |s: &mut State| s.source.server_mut().compact(id))
                        .child(
                            text(language::desktop("Compact now", "Compactar ya"))
                                .font(type_::SMALL)
                                .color(t.ink_1),
                        ),
                    ),
            );
        }
        // The cost of the thread's turns: its own priced turns where the
        // server priced them, the window's own figure where it did not.
        let cost = context
            .as_ref()
            .and_then(|context| context.cost.as_ref())
            .and_then(|cost| cost.total)
            .or(window.cost);
        if let Some(cost) = cost {
            out = out.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(text(message("side.cost")).font(type_::UI).color(t.ink_2))
                    .child(el().grow(1.))
                    .child(
                        text(format!("${cost:.2}"))
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    ),
            );
        }
    }
    // The plan windows: what protection says is left, per provider.
    if let Some(protection) = s.source.server().protection()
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
