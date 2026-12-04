//! The Stats screen: the account's own usage, as the server's stats answer
//! carries it — tokens, cost, a day chart by model, the activity heatmap,
//! and the by-provider and by-model tables, over the ranges the TUI offers.

use moxen_agent_data::{
    language::{self, message},
    mock::MockSource,
    model::ThreadSource,
    stats::{self as usage, StatsRange},
};
use moxen_ui::{
    Palette, Theme, controls, field, icons, marks,
    tokens::{radius, type_},
};
use rune::{Align, Color, El, ScrollSpec, Side, col, el, icon, row, text};

use crate::State;

/// Everything the screen carries between frames. The mock source is the
/// desktop's own answer store; the live server is never read. The stats
/// fixture it answers with is the render harness's `--fixture` flag, the
/// same one the thread fixtures read.
pub struct Ui {
    pub open: bool,
    pub range: StatsRange,
    pub source: MockSource,
}

impl Default for Ui {
    fn default() -> Self {
        let fixture = moxen_agent_data::mock::StatsFixture::from_flag(
            crate::state::arg_value("--fixture").as_deref(),
        );
        Self {
            open: false,
            range: StatsRange::default(),
            source: MockSource::default().with_stats(fixture),
        }
    }
}

/// Open the popover, with the range the snapshot or the caller asked for.
pub fn open(s: &mut State, range: Option<&str>) {
    s.stats.open = true;
    s.stats.range = match range {
        Some("7d") => StatsRange::Day7,
        Some("30d") => StatsRange::Month30,
        _ => StatsRange::All,
    };
}

/// The sidebar footer's chart button: the same button opens and closes.
pub fn toggle(s: &mut State) {
    if s.stats.open {
        s.stats.open = false;
    } else {
        open(s, None);
    }
}

/// The stats popover: a large panel anchored above the sidebar footer's
/// chart button, over the app the page behind it keeps. Escape, a click
/// outside and the same button again all close it.
pub fn popover(s: &State, theme: Theme, w: f32, h: f32) -> El {
    let t = theme.palette();
    let width = (w - 48.).clamp(760., 880.);
    let inner = width - 40.;
    let mut panel = col()
        .key("stats-popover")
        .w(width)
        .max_h((h * 0.8).max(320.))
        .radius(radius::LG)
        .role("dialog")
        .label(language::desktop("Stats", "Estadísticas"))
        .fill(t.surface_float)
        .focusable(true)
        .no_focus_ring()
        .modal_tx(true, |s: &mut State, _| s.stats.open = false)
        .child(header(s, theme));
    let answer = s.stats.source.stats(s.stats.range);
    let body = match answer.as_deref().and_then(|state| state.data.as_ref()) {
        // No data and no error: the read has not answered yet.
        None if answer
            .as_deref()
            .and_then(|state| state.error.as_ref())
            .is_none() =>
        {
            reading(theme)
        }
        None => answer_missing(
            &answer
                .as_deref()
                .and_then(|state| state.error.clone())
                .unwrap_or_default(),
            theme,
        ),
        Some(data) if data.sessions == 0 && data.total_tokens == 0 => nothing_yet(theme),
        Some(data) => content(s, data, theme, inner),
    };
    panel = panel.child(
        col()
            .key("stats-scroll")
            .w_full()
            .min_h(0.)
            .shrink()
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.)
            .child(col().w_full().px(20.).py(16.).child(body)),
    );
    moxen_ui::tokens::Elevation::Float
        .apply(panel, theme)
        .focus_return("stats")
        .anchored_fit("stats", Side::Top, Align::Start, 10.)
}

/// The panel's own content, once an answer holds something to read.
fn content(s: &State, data: &usage::StatsData, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let mut out = col().key("stats").w_full().gap(16.);
    // The whole page: totals and the heatmap side by side, the day chart
    // under them, then the two tables.
    let mut top = row().w_full().gap(16.).items_start();
    top = top.child(col().grow(1.).min_w(0.).gap(16.).child(totals(data, theme)));
    top = top.child(el().w(340.).child(heatmap_card(s, data, theme)));
    out = out.child(top);
    out = out.child(daily_chart(s, data, theme, width));
    let mut tables = row().w_full().gap(16.).items_start();
    tables = tables
        .child(col().grow(1.).min_w(0.).child(providers_table(data, theme)))
        .child(col().grow(1.).min_w(0.).child(models_table(data, theme)));
    out = out.child(tables);
    if data.cost_usd.is_some() {
        let note = if data.unpriced_turns > 0 {
            message("stats.costNote")
        } else {
            message("stats.apiNote")
        };
        out = out.child(text(note).font(type_::SMALL).color(t.ink_3).pl(4.));
    }
    out
}

/// The title, the range segmented control and the close button — the one
/// part of the panel that never scrolls.
fn header(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let mut modes = row()
        .key("stats-ranges")
        .gap(2.)
        .padding(2.)
        .radius(radius::MD)
        .fill(t.surface_sunk)
        .border_sides([1., 1., 1., 1.], t.line_1);
    for (range, key) in [
        (StatsRange::All, "stats.range.all"),
        (StatsRange::Month30, "stats.range.30d"),
        (StatsRange::Day7, "stats.range.7d"),
    ] {
        let chosen = s.stats.range == range;
        modes = modes.child(
            controls::button(
                row().h(24.).px(10.).items_center().radius(radius::SM),
                &format!("stats-range-{}", range.wire()),
                message(key),
                t,
            )
            .role("tab")
            .checked(chosen)
            .fill(if chosen {
                t.surface_float
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut State| s.stats.range = range)
            .child(
                text(message(key))
                    .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                    .color(if chosen { t.ink_1 } else { t.ink_2 }),
            ),
        );
    }
    row()
        .key("stats-header")
        .w_full()
        .items_center()
        .gap(12.)
        .px(20.)
        .py(12.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(
            text(language::desktop("Stats", "Estadísticas"))
                .font(type_::TITLE)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.),
        )
        .child(modes)
        .child(
            controls::icon_button(
                "stats-close",
                language::desktop("Close", "Cerrar"),
                &icons::CLOSE,
                t,
                true,
            )
            .on_press(|s: &mut State| s.stats.open = false),
        )
}

/// What the panel says while the read has not answered: the spinner is the
/// words, until an answer arrives.
fn reading(theme: Theme) -> El {
    let t = theme.palette();
    col()
        .key("stats-loading")
        .w_full()
        .items_center()
        .py(48.)
        .child(
            text(message("stats.loading"))
                .font(type_::UI)
                .color(t.ink_3),
        )
}

/// What the panel says when the answer holds nothing: an account with no
/// usage in this range yet.
fn nothing_yet(theme: Theme) -> El {
    let t = theme.palette();
    col()
        .key("stats-empty")
        .w_full()
        .items_center()
        .gap(6.)
        .py(48.)
        .child(
            text(message("stats.empty"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_2),
        )
        .child(
            text(language::desktop(
                "Usage gathers here after the first turn.",
                "El uso se acumula aquí tras el primer turno.",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        )
}

/// What the panel says when the read could not answer: the server's own
/// error, in a notice.
fn answer_missing(error: &str, theme: Theme) -> El {
    if error.is_empty() {
        return reading(theme);
    }
    let t = theme.palette();
    col().w_full().py(16.).child(field::inline_notice(
        "stats-error",
        &language::fill("stats.error", &[("{message}", error)]),
        true,
        t,
    ))
}

/// The headline numbers: total tokens, cost, and the small facts the TUI
/// lays out in rows — sessions, messages, turns, days, streak, peak, model.
fn totals(data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let pairs: [(String, String); 8] = [
        (
            message("stats.sessions").to_string(),
            grouped(data.sessions),
        ),
        (
            message("stats.messages").to_string(),
            grouped(data.messages),
        ),
        (message("stats.turns").to_string(), grouped(data.turns)),
        (
            message("stats.activeDays").to_string(),
            grouped(data.active_days),
        ),
        (
            message("stats.bestStreak").to_string(),
            language::plural(
                "stats.days.one",
                "stats.days.other",
                data.best_streak as usize,
            ),
        ),
        (
            message("stats.peakHour").to_string(),
            data.peak_hour
                .map(usage::format_hour)
                .unwrap_or_else(|| "—".into()),
        ),
        (
            message("stats.favoriteModel").to_string(),
            data.favorite_model.clone().unwrap_or_else(|| "—".into()),
        ),
        (message("stats.cost").to_string(), headline_cost(data)),
    ];
    let mut headline = row().w_full().items_end().gap(28.);
    headline = headline.child(
        col()
            .gap(4.)
            .child(
                text(message("stats.tokens"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            )
            .child(
                text(usage::format_count(data.total_tokens))
                    .font(type_::DISPLAY)
                    .color(t.ink_1),
            ),
    );
    headline = headline.child(
        col()
            .gap(4.)
            .child(
                text(message("stats.cost"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            )
            .child(text(headline_cost(data)).font(type_::TITLE).color(t.ink_1)),
    );
    // The facts read as pairs of label and value, two to a row.
    let mut facts = col().w_full().gap(8.);
    for pair in pairs.chunks(2) {
        let mut fact_row = row().w_full().gap(16.);
        for (label, value) in pair {
            fact_row = fact_row.child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(
                        text(label)
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .w_full()
                            .wrap(),
                    )
                    .child(
                        text(value)
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .w_full()
                            .wrap(),
                    ),
            );
        }
        facts = facts.child(fact_row);
    }
    col()
        .key("stats-totals")
        .w_full()
        .radius(12.)
        .fill(t.surface_raised)
        .px(20.)
        .py(16.)
        .gap(14.)
        .child(headline)
        .child(facts)
}

/// The headline cost in words: the figure, a plus where some turns
/// reported none, or that nobody did.
fn headline_cost(data: &usage::StatsData) -> String {
    match data.cost_usd {
        None => message("stats.unpriced").to_string(),
        Some(cost) if data.unpriced_turns > 0 => {
            format!("{}+", usage::format_cost(cost))
        }
        Some(cost) => usage::format_cost(cost),
    }
}

/// One activity square of the heatmap, graded in quarters of the busiest
/// day of the range, grey for active days outside it.
fn heat_cell(cell: &usage::HeatCell, t: Palette) -> El {
    let fill = match (cell.level, cell.muted) {
        (0, _) => t.chart_grid,
        (_, true) => t.ink_disabled,
        (level, false) => t.accent.alpha(match level {
            1 => 0.3,
            2 => 0.55,
            3 => 0.8,
            _ => 1.0,
        }),
    };
    el().key(format!("heat-{}", cell.day))
        .size(11., 11.)
        .radius(2.)
        .fill(fill)
}

/// The heatmap card: the last weeks as a grid, Monday first, with the
/// months labelled where their first week starts.
fn heatmap_card(s: &State, data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let today = usage::today_key(now_ms);
    let weeks = 18;
    let map = usage::heatmap(&data.daily, &today, weeks, s.stats.range);
    let step = 14.;
    let mut months = el().key("heat-months").w_full().h(14.);
    for (week, month) in &map.month_starts {
        let name = month_name(*month);
        months = months.child(
            el().absolute(*week as f32 * step, 0.)
                .child(text(name).font(type_::MICRO).color(t.ink_3)),
        );
    }
    let mut grid = col().key("heat-grid").gap(3.);
    for weekday_row in &map.rows {
        let mut grid_row = row().gap(3.);
        for cell in weekday_row {
            grid_row = grid_row.child(match cell {
                Some(cell) => heat_cell(cell, t),
                None => el().size(11., 11.).radius(2.).fill(Color::TRANSPARENT),
            });
        }
        grid = grid.child(grid_row);
    }
    col()
        .key("stats-heatmap")
        .w_full()
        .gap(8.)
        .child(
            text(language::desktop("Activity", "Actividad"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .pl(4.),
        )
        .child(
            col()
                .w_full()
                .radius(12.)
                .fill(t.surface_raised)
                .px(16.)
                .py(14.)
                .gap(8.)
                .child(months)
                .child(grid),
        )
}

/// Tokens per day as stacked columns, one colour a model, with the axis
/// and the legend the TUI's chart carries.
fn daily_chart(s: &State, data: &usage::StatsData, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let today = usage::today_key(now_ms);
    // The span the range covers, and how many days a column gathers.
    let span = match s.stats.range {
        StatsRange::Day7 => 7,
        StatsRange::Month30 => 30,
        StatsRange::All => data
            .daily
            .first()
            .map(|day| usage::all_time_span(&day.day, now_ms))
            .unwrap_or(7),
    };
    let columns = span.min(21);
    let per_column = (span as f32 / columns as f32).ceil() as i64;
    let rows = 12usize;
    let bars = usage::stacked_bars(&data.daily, &today, columns, rows, per_column);
    let peak = usage::tallest_column(&data.daily, &today, columns, per_column);
    // The legend's buckets name the colours; everything unlisted is grey.
    let (buckets, other_count) = usage::top_models(&data.by_model, 4);
    let color_of = |key: &str| -> Color {
        let at = buckets.iter().position(|bucket| bucket.key == key);
        match at {
            Some(at) if buckets[at].key != usage::OTHER_KEY => series_color(at, t),
            _ => t.ink_disabled,
        }
    };
    let card_w = width - 48.;
    let gap = 6.;
    let column_w = ((card_w - 32. - (columns as f32 - 1.) * gap) / columns as f32).max(8.);
    let unit = 10.;
    let mut plot = row()
        .key("stats-chart-plot")
        .w_full()
        .items_end()
        .gap(gap)
        .h(rows as f32 * unit);
    for (at, segments) in bars.iter().enumerate() {
        let mut column = col().key(format!("chart-column-{at}")).w(column_w).gap(1.);
        let total: usize = segments.iter().map(|(_, rows)| rows).sum();
        let _ = total;
        for (key, rows) in segments.iter().rev() {
            column = column.child(
                el().w_full()
                    .h(*rows as f32 * unit)
                    .radius(2.)
                    .fill(color_of(key)),
            );
        }
        plot = plot.child(column);
    }
    let start = usage::add_days(&today, -((columns as i64 * per_column) - 1))
        .unwrap_or_else(|| today.clone());
    let axis = row()
        .w_full()
        .items_center()
        .child(
            text(short_date(&start))
                .font(type_::SMALL)
                .color(t.ink_3)
                .grow(1.)
                .min_w(0.),
        )
        .child(
            text(message("stats.today"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    let mut legend = row().w_full().gap(12.).flex_wrap();
    for bucket in &buckets {
        let at = buckets
            .iter()
            .position(|other| other.key == bucket.key)
            .unwrap_or(0);
        let color = if bucket.key == usage::OTHER_KEY {
            t.ink_disabled
        } else {
            series_color(at, t)
        };
        legend = legend.child(
            row()
                .items_center()
                .gap(5.)
                .child(el().size(8., 8.).radius(2.).fill(color))
                .child(
                    text(bucket.model_name(other_count))
                        .font(type_::SMALL)
                        .color(t.ink_2),
                ),
        );
    }
    let mut head = row().w_full().items_center().gap(8.);
    head = head.child(
        text(message("stats.chartTitle"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    head = head.child(
        text(usage::format_count(peak))
            .font(type_::SMALL)
            .color(t.ink_3),
    );
    col().key("stats-chart").w_full().gap(8.).child(head).child(
        col()
            .w_full()
            .radius(12.)
            .fill(t.surface_raised)
            .px(16.)
            .py(14.)
            .gap(10.)
            .child(plot)
            .child(axis)
            .child(legend),
    )
}

/// The by-provider table: mark, name, sessions, usage and cost a row.
fn providers_table(data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let head = table_head(
        "stats-providers-head",
        &[
            message("stats.byProvider"),
            message("stats.sessions"),
            language::desktop("Usage", "Uso"),
            message("stats.cost"),
        ],
        t,
    );
    let mut rows = vec![head];
    for bucket in data.by_provider.iter().filter(|b| b.tokens > 0) {
        rows.push(
            row()
                .key(format!("stats-provider-{}", bucket.key))
                .w_full()
                .items_center()
                .gap(10.)
                .py(10.)
                .child(provider_tile(&bucket.key, t))
                .child(
                    text(provider_name(&bucket.key))
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                )
                .child(
                    text(grouped(bucket.sessions))
                        .font(type_::UI)
                        .color(t.ink_2)
                        .w(56.),
                )
                .child(
                    text(bucket.usage_line())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w(190.)
                        .wrap(),
                )
                .child(
                    row()
                        .w(64.)
                        .justify_end()
                        .child(text(bucket.cost_text()).font(type_::UI).color(t.ink_1)),
                ),
        );
    }
    field::group("stats-providers", None, None, rows, theme)
}

/// The by-model table: colour, name, share bar, usage and cost a row.
fn models_table(data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let (buckets, other_count) = usage::top_models(&data.by_model, 4);
    let head = table_head(
        "stats-models-head",
        &[
            language::desktop("By model", "Por modelo"),
            language::desktop("Share", "Cuota"),
            language::desktop("Usage", "Uso"),
            message("stats.cost"),
        ],
        t,
    );
    let mut rows = vec![head];
    for (at, bucket) in buckets.iter().enumerate() {
        let color = if bucket.key == usage::OTHER_KEY {
            t.ink_disabled
        } else {
            series_color(at, t)
        };
        let share = bucket.share.clamp(0., 1.);
        rows.push(
            row()
                .key(format!("stats-model-{}", bucket.key))
                .w_full()
                .items_center()
                .gap(10.)
                .py(10.)
                .child(el().size(8., 8.).radius(2.).fill(color).mt(1.))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(4.)
                        .child(
                            text(bucket.model_name(other_count))
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            row()
                                .w_full()
                                .h(4.)
                                .radius(2.)
                                .fill(t.overlay_pressed)
                                .child(el().h(4.).w((share * 100.) as f32).radius(2.).fill(color)),
                        ),
                )
                .child(
                    text(format!("{}%", (share * 100.).round()))
                        .font(type_::UI)
                        .color(t.ink_2)
                        .w(44.),
                )
                .child(
                    text(bucket.usage_line())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w(190.)
                        .wrap(),
                )
                .child(
                    row()
                        .w(64.)
                        .justify_end()
                        .child(text(bucket.cost_text()).font(type_::UI).color(t.ink_1)),
                ),
        );
    }
    field::group("stats-models", None, None, rows, theme)
}

/// A table's own head row: the first label grows, the rest keep widths.
fn table_head(key: &str, labels: &[&str], t: Palette) -> El {
    let mut head = row().key(key).w_full().items_center().gap(10.).py(8.);
    for (at, label) in labels.iter().enumerate() {
        if at == 0 {
            head = head.child(
                text(*label)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
        } else {
            head = head.child(
                row()
                    .w(match at {
                        1 => 48.,
                        2 => 190.,
                        _ => 56.,
                    })
                    .justify_end()
                    .child(text(*label).font(type_::SMALL).color(t.ink_3)),
            );
        }
    }
    head
}

/// One of the palette's category colours, for a model's series.
fn series_color(at: usize, t: Palette) -> Color {
    [
        t.cat_blue,
        t.cat_green,
        t.cat_orange,
        t.cat_purple,
        t.cat_teal,
        t.cat_pink,
        t.cat_yellow,
        t.cat_indigo,
    ][at % 8]
}

/// The provider's mark, or its monogram, as the settings pages draw it.
fn provider_tile(kind: &str, t: Palette) -> El {
    if let Some(mark) = marks::mark(kind) {
        return el()
            .size(18., 18.)
            .center()
            .child(icon(mark, 17.).color(marks::color(kind, t)));
    }
    let mono = marks::monogram(kind).unwrap_or(kind);
    el().size(18., 18.)
        .center()
        .radius(4.)
        .fill(t.overlay_hover)
        .child(text(mono).font(type_::MICRO).color(marks::color(kind, t)))
}

/// The provider's own name, as the TUI's stats modal writes it.
fn provider_name(kind: &str) -> String {
    match kind {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        "chatgpt" => "ChatGPT".into(),
        "antigravity" | "agy" => "Antigravity".into(),
        "vibe" => "Mistral Vibe".into(),
        "opencode" | "opencode/opencode" => "OpenCode".into(),
        other => language::capitalized(other),
    }
}

/// A month's short name, as the heatmap labels its weeks.
fn month_name(month: u32) -> &'static str {
    language::desktop(
        [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][(month.clamp(1, 12) as usize - 1) % 12],
        [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ][(month.clamp(1, 12) as usize - 1) % 12],
    )
}

/// A day key as the axis writes it: "Nov 12".
fn short_date(day: &str) -> String {
    let (month, date) = match day.split('-').nth(1).and_then(|m| m.parse::<u32>().ok()) {
        Some(month) => (
            month_name(month),
            day.split('-')
                .nth(2)
                .unwrap_or_default()
                .trim_start_matches('0'),
        ),
        None => return day.to_string(),
    };
    format!("{month} {date}")
}

/// A count with thousands separators, the way the tables read.
fn grouped(value: i64) -> String {
    let raw = value.to_string();
    let mut out = String::new();
    for (at, byte) in raw.bytes().enumerate() {
        if at > 0 && (raw.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(byte as char);
    }
    out
}

#[cfg(test)]
mod month_tests {
    use super::month_name;

    #[test]
    fn a_malformed_month_picks_the_nearest_name_instead_of_panicking() {
        assert_eq!(month_name(0), month_name(1));
        assert_eq!(month_name(13), month_name(12));
        assert_eq!(month_name(11), month_name(11));
    }
}
