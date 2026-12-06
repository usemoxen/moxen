//! The Context tab: the context window's meter with its category split, the
//! compaction line, the cost, and the provider's plan windows — from the
//! thread's context answer and the usage protection the server reports.

use moxen_agent_data::{
    catalog::CatalogState,
    language::{self, message},
    model::ThreadId,
    usage::{CategoryKind, context_shares, format_credits, plan_usage_groups},
};
use moxen_ui::{Palette, Theme, tokens::type_};
use rune::{Color, El, col, el, row, text};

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

/// A category's colour, by its name, in the palette's own context tokens:
/// the same category keeps its colour whatever its rank (the TUI's
/// `categoryColor`).
fn category_color(name: &str, kind: CategoryKind, t: Palette) -> Color {
    match kind {
        CategoryKind::Free => return t.overlay_pressed,
        CategoryKind::Buffer => return t.ctx_buffer,
        CategoryKind::Used => {}
    }
    let name = name.to_ascii_lowercase();
    if name.contains("message") {
        t.ctx_messages
    } else if name.contains("mcp") && name.contains("instruction") {
        t.ctx_mcp_ins
    } else if name.contains("mcp") {
        t.ctx_mcp
    } else if name.contains("system") {
        t.ctx_system
    } else if name.contains("reason") || name.contains("think") {
        t.ctx_memory
    } else if name.contains("tool") {
        t.ctx_tools
    } else if name.contains("skill") {
        t.ctx_skills
    } else if name.contains("memory") {
        t.ctx_memory
    } else {
        t.ctx_buffer
    }
}

/// A bar whose parts share its width by weight, whatever width the panel
/// lays it out at: each part grows from nothing by its share.
fn weighted(key: &str, height: f32, parts: Vec<(f32, Color)>, track: Color) -> El {
    let mut bar = row()
        .key(key)
        .w_full()
        .h(height)
        .radius(height / 2.)
        .clip_rounded(height / 2.)
        .fill(track);
    for (weight, color) in parts.into_iter().filter(|(weight, _)| *weight > 0.) {
        bar = bar.child(el().w(0.).grow(weight).h(height).fill(color));
    }
    bar
}

/// A section: its heading with what it is about beside it, then its body.
fn section(key: &str, label: &str, meta: Option<&str>, body: El, t: Palette) -> El {
    col()
        .key(key)
        .w_full()
        .gap(8.)
        .child(heading(&format!("{key}-head"), label, meta, t))
        .child(body)
}

/// A name and a dollar figure on one line.
fn cost_line(name: &str, cost: Option<f64>, t: Palette) -> El {
    row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            text(name)
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .child(
            text(cost.map_or_else(|| "—".to_string(), dollars))
                .font(type_::UI.features("'tnum' 1"))
                .color(t.ink_1),
        )
}

/// Dollars as the TUI writes them: cents, and more places below a cent.
fn dollars(cost: f64) -> String {
    if cost > 0. && cost < 0.01 {
        format!("${cost:.4}")
    } else {
        format!("${cost:.2}")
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
    tools: Vec<moxen_agent_data::usage::ToolShare>,
    provider_cost: Vec<moxen_agent_data::usage::ProviderCost>,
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
            tools: breakdown
                .map(|breakdown| breakdown.tools.clone())
                .unwrap_or_default(),
            provider_cost: breakdown
                .map(|breakdown| breakdown.provider_cost.clone())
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
    let thread_cost = context.as_ref().and_then(|context| context.cost.clone());
    let cost = thread_cost
        .as_ref()
        .and_then(|cost| cost.total)
        .or(window.cost);
    let mut out = col().key("inspector-context").w_full().gap(20.);

    // The window: "210K / 400K · 52% · $17.14", the bar split by category
    // with the auto-compact mark, and how far that mark is.
    let max = window.max.filter(|max| *max > 0);
    let mut figure = vec![tokens(window.used)];
    let mut rest = match max {
        Some(max) => format!(
            "/ {} · {}%",
            tokens(max),
            (window.used as f64 / max as f64 * 100.).round() as i64
        ),
        None => message("side.tokens_in_context_be58").trim().to_string(),
    };
    if let Some(cost) = cost {
        rest.push_str(&format!(" · {}", dollars(cost)));
    }
    figure.push(rest);
    let head = row()
        .w_full()
        .items_end()
        .gap(6.)
        .child(
            text(&figure[0])
                .font(type_::TITLE.features("'tnum' 1"))
                .color(t.ink_1),
        )
        .child(
            text(&figure[1])
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3)
                .pb(2.),
        );
    let mut usage_body = col().w_full().gap(8.).child(head);
    let shares = context_shares(&window.categories, max, window.used);
    if let Some(max) = max {
        let parts: Vec<(f32, Color)> = if shares.is_empty() {
            vec![(window.used as f32, t.ctx_messages)]
        } else {
            shares
                .iter()
                .filter(|share| share.kind != CategoryKind::Free)
                .map(|share| {
                    (
                        share.tokens as f32,
                        category_color(share.name, share.kind, t),
                    )
                })
                .collect()
        };
        let filled: f32 = parts.iter().map(|(weight, _)| weight).sum();
        let mut parts = parts;
        parts.push(((max as f32 - filled).max(0.), Color::TRANSPARENT));
        let mut bar = col()
            .w_full()
            .child(weighted("context-bar", 10., parts, t.overlay_pressed));
        if let Some(threshold) = window.threshold.filter(|value| *value > 0 && *value < max) {
            // The mark sits at the threshold's share of the bar.
            bar = bar.child(
                row()
                    .key("context-threshold")
                    .absolute(0., -2.)
                    .w_full()
                    .h(14.)
                    .child(el().w(0.).grow(threshold as f32))
                    .child(el().w(2.).h(14.).radius(1.).fill(t.state_wait))
                    .child(el().w(0.).grow((max - threshold) as f32)),
            );
        }
        usage_body = usage_body.child(bar);
        if let Some(threshold) = window.threshold.filter(|value| *value > 0) {
            let to_go = (threshold - window.used).max(0);
            usage_body = usage_body.child(
                row()
                    .key("context-compaction")
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(
                        text(format!(
                            "{}{}",
                            language::fill("side.autoCompactsAt", &[("{at}", &tokens(threshold))]),
                            language::fill("side.toGo", &[("{count}", &tokens(to_go))])
                        ))
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                    )
                    .child(
                        moxen_ui::controls::button(
                            row().h(24.).px(10.).items_center().radius(12.),
                            "context-compact",
                            language::desktop("Compact now", "Compactar ya"),
                            t,
                        )
                        .fill(t.overlay_hover)
                        .border(1., t.line_1)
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
    }
    out = out.child(section(
        "context-usage",
        message("side.context_usage_5621"),
        Some(if window.live {
            language::desktop("live", "en vivo")
        } else {
            message("side.last_reading_d532")
        }),
        usage_body,
        t,
    ));

    // The categories with their share of the window, buffer and free last.
    if !shares.is_empty() {
        let mut list = col().w_full().gap(6.);
        for share in &shares {
            let quiet = share.kind != CategoryKind::Used;
            list = list.child(
                row()
                    .key(format!("context-category-{}", share.name.replace(' ', "-")))
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(
                        el().size(8., 8.)
                            .radius(2.)
                            .fill(category_color(share.name, share.kind, t))
                            .border(
                                if share.kind == CategoryKind::Free {
                                    1.
                                } else {
                                    0.
                                },
                                t.line_2,
                            ),
                    )
                    .child(
                        text(share.name.trim())
                            .font(type_::UI)
                            .color(if quiet { t.ink_3 } else { t.ink_2 })
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        text(tokens(share.tokens))
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_2),
                    )
                    .child(
                        text(format!("{:.1}%", share.percent))
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_3)
                            .w(44.)
                            .align(rune::Align::End),
                    ),
            );
        }
        out = out.child(section(
            "context-categories",
            message("side.usage_by_category_5014"),
            None,
            list,
            t,
        ));
    }

    // The tools whose results weigh most, as bars against the heaviest.
    if !window.tools.is_empty() {
        let mut tools = window.tools.clone();
        tools.sort_by_key(|tool| std::cmp::Reverse(tool.tokens));
        let top = tools.first().map_or(1, |tool| tool.tokens.max(1));
        let mut list = col().w_full().gap(6.);
        for tool in tools.iter().take(5) {
            list = list.child(
                row()
                    .key(format!("context-tool-{}", tool.name))
                    .w_full()
                    .items_center()
                    .gap(10.)
                    // A tool reads by its name as the transcript writes it
                    // ("Moxen · Memory save"), never as the wire id
                    // (`mcp__moxen__memory_save`).
                    .child(
                        text(moxen_agent_data::usage::pretty_tool_name(&tool.name))
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .w(150.)
                            .truncate(),
                    )
                    .child(el().grow(1.).min_w(0.).child(weighted(
                        &format!("context-tool-bar-{}", tool.name),
                        6.,
                        vec![
                            (tool.tokens as f32, t.ctx_tools),
                            ((top - tool.tokens) as f32, Color::TRANSPARENT),
                        ],
                        t.overlay_pressed,
                    )))
                    .child(
                        text(tokens(tool.tokens))
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_3)
                            .w(44.)
                            .align(rune::Align::End),
                    ),
            );
        }
        out = out.child(section(
            "context-tools",
            message("side.heaviest_tools_a33c"),
            None,
            list,
            t,
        ));
    }

    // What the thread's turns cost, by model: the API-equivalent price.
    if let Some(thread_cost) = thread_cost
        .as_ref()
        .filter(|cost| !cost.by_model.is_empty())
    {
        let mut list = col().w_full().gap(6.);
        for model in &thread_cost.by_model {
            list = list.child(cost_line(&model.model, model.cost, t));
        }
        if thread_cost.unpriced_turns > 0 {
            list = list.child(
                text(language::fill(
                    "side.costPartial",
                    &[("{count}", &thread_cost.unpriced_turns.to_string())],
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .wrap(),
            );
        }
        out = out.child(section(
            "context-cost",
            message("side.costByModel"),
            Some(message("side.apiEquivalent")),
            list,
            t,
        ));
    }

    // The provider's own session spend, as it reports it.
    let selection = s.source.server().selection(id);
    let provider_name =
        selection
            .as_ref()
            .and_then(|selection| match s.source.server().catalog() {
                CatalogState::Ready(catalog) => catalog
                    .provider(&selection.instance)
                    .map(|provider| provider.name.clone()),
                _ => None,
            });
    if !window.provider_cost.is_empty() {
        let mut list = col().w_full().gap(6.);
        if let Some(name) = &provider_name {
            list = list.child(
                text(language::fill(
                    "side.providerCostSplit",
                    &[("{name}", name)],
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .wrap(),
            );
        }
        for model in &window.provider_cost {
            list = list.child(cost_line(&model.model, Some(model.cost), t));
        }
        let total = window.cost.map(dollars);
        out = out.child(section(
            "context-session",
            message("side.currentSession"),
            total.as_deref(),
            list,
            t,
        ));
    }

    // The plan windows and optional remaining credits of the thread's own
    // account, grouped by model family when a provider reports multiple pools
    // (such as Antigravity's Gemini and Claude & GPT) so labels stay legible.
    let limits = s.source.server().limits();
    let provider_limits = selection.as_ref().and_then(|selection| {
        limits
            .as_ref()
            .and_then(|limits| limits.for_instance(&selection.instance))
            .filter(|limits| !limits.windows.is_empty() || limits.credits.is_some())
            .cloned()
            .or_else(|| match s.source.server().catalog() {
                CatalogState::Ready(catalog) => catalog
                    .provider(&selection.instance)
                    .and_then(|provider| provider.usage_limits.as_ref())
                    .filter(|limits| !limits.windows.is_empty() || limits.credits.is_some())
                    .cloned(),
                _ => None,
            })
    });
    if let Some(provider_limits) = provider_limits {
        let groups = plan_usage_groups(&provider_limits.windows);
        let grouped = groups.iter().any(|group| group.title.is_some());
        let label_w = if grouped { 54. } else { 72. };
        let mut list = col().w_full().gap(10.);
        for (group_idx, group) in groups.iter().enumerate() {
            let mut block = col().w_full().gap(6.);
            if let Some(title) = &group.title {
                block = block.child(
                    text(title.as_str())
                        .key(format!("context-plan-group-{group_idx}"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                );
            }
            for window in &group.rows {
                let used = window.used_percent.clamp(0., 100.);
                let color = if used >= 90. {
                    t.state_fail
                } else if used >= 60. {
                    t.state_wait
                } else {
                    t.accent
                };
                block = block.child(
                    row()
                        .key(format!("context-plan-{}", window.id))
                        .w_full()
                        .items_center()
                        .gap(10.)
                        .child(
                            text(window.label.trim())
                                .font(type_::UI)
                                .color(t.ink_2)
                                .w(label_w)
                                .truncate(),
                        )
                        .child(el().grow(1.).min_w(0.).child(weighted(
                            &format!("context-plan-bar-{}", window.id),
                            6.,
                            vec![
                                (used as f32, color),
                                ((100. - used) as f32, Color::TRANSPARENT),
                            ],
                            t.overlay_pressed,
                        )))
                        .child(
                            text(format!("{}%", used.round()))
                                .font(type_::SMALL.features("'tnum' 1"))
                                .color(t.ink_2)
                                .w(36.)
                                .align(rune::Align::End),
                        )
                        .child(
                            text(
                                window
                                    .resets_at
                                    .as_deref()
                                    .map(|reset| format!("↻ {}", until(reset)))
                                    .unwrap_or_default(),
                            )
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_3)
                            .w(64.)
                            .align(rune::Align::End),
                        ),
                );
            }
            list = list.child(block);
        }
        if let Some(credits) = provider_limits.credits {
            list = list.child(
                row()
                    .key("context-plan-credits")
                    .w_full()
                    .items_center()
                    .pt(2.)
                    .child(
                        text(message("side.remaining_credits_9c4e"))
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .grow(1.),
                    )
                    .child(
                        text(format_credits(credits))
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_2),
                    ),
            );
        }
        out = out.child(section(
            "context-plans",
            message("side.plan_usage_48f7"),
            provider_name.as_deref(),
            list,
            t,
        ));
    }
    out
}
