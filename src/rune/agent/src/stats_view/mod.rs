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
    top = top.child(
        col()
            .grow(1.)
            .min_w(0.)
            .child(totals(data, theme, width - HEATMAP_W - 16.)),
    );
    top = top.child(el().w(HEATMAP_W).child(heatmap_card(s, data, theme)));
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

/// The headline card: the two numbers the panel leads with — total tokens
/// and cost — over the facts that describe them, four to a row with
/// hairlines between.
fn totals(data: &usage::StatsData, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let mut headline = row().w_full().items_end().gap(20.);
    headline = headline.child(fact_figure(
        message("stats.tokens"),
        &usage::format_count(data.total_tokens),
        type_::DISPLAY,
        t,
    ));
    headline = headline.child(el().w(1.).h(34.).fill(t.line_1));
    headline = headline.child(fact_figure(
        message("stats.cost"),
        &headline_cost(data),
        type_::DISPLAY,
        t,
    ));
    // Tokens a day, over the days that hold any.
    let per_day = if data.active_days > 0 {
        usage::format_count(data.total_tokens / data.active_days.max(1))
    } else {
        "—".to_string()
    };
    let facts: [(&str, String); 8] = [
        (message("stats.sessions"), grouped(data.sessions)),
        (message("stats.messages"), grouped(data.messages)),
        (message("stats.turns"), grouped(data.turns)),
        (message("stats.activeDays"), grouped(data.active_days)),
        (
            message("stats.bestStreak"),
            language::plural(
                "stats.days.one",
                "stats.days.other",
                data.best_streak.max(0) as usize,
            ),
        ),
        (
            message("stats.peakHour"),
            data.peak_hour
                .map(usage::format_hour)
                .unwrap_or_else(|| "—".into()),
        ),
        (
            message("stats.favoriteModel"),
            data.favorite_model.clone().unwrap_or_else(|| "—".into()),
        ),
        (language::desktop("Tokens a day", "Tokens al día"), per_day),
    ];
    let mut grid = col().w_full().gap(10.);
    // Four equal columns: a grow would size them by their words, and the
    // hairlines would drift.
    let cell_w = ((width - 40.) / 4.).max(64.);
    for (at, line) in facts.chunks(4).enumerate() {
        if at > 0 {
            grid = grid.child(el().w_full().h(1.).fill(t.line_1));
        }
        let mut cells = row().w_full();
        for (at, (label, value)) in line.iter().enumerate() {
            let mut cell = col().min_w(0.).gap(2.).w(cell_w);
            if at > 0 {
                cell = cell.border_sides([0., 0., 0., 1.], t.line_1).pl(12.);
            }
            cells = cells.child(
                cell.child(
                    text(*label)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .wrap(),
                )
                .child(
                    text(value)
                        .font(type_::UI_MEDIUM.features("'tnum' 1"))
                        .color(t.ink_1)
                        .w_full()
                        .wrap(),
                ),
            );
        }
        grid = grid.child(cells);
    }
    col()
        .key("stats-totals")
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .px(20.)
        .py(16.)
        .gap(16.)
        .child(headline)
        .child(grid)
}

/// One headline figure: its quiet label above the number itself.
fn fact_figure(label: &str, value: &str, font: rune::TextStyle, t: Palette) -> El {
    col()
        .gap(2.)
        .child(text(label).font(type_::SMALL).color(t.ink_3))
        .child(text(value).font(font.features("'tnum' 1")).color(t.ink_1))
}

/// The headline cost in words: the figure, a plus where some turns
/// reported none, or that nobody did.
fn headline_cost(data: &usage::StatsData) -> String {
    match data.cost_usd {
        None => language::capitalized(message("stats.unpriced")),
        Some(cost) if data.unpriced_turns > 0 => {
            format!("{}+", usage::format_cost(cost))
        }
        Some(cost) => usage::format_cost(cost),
    }
}

/// The cost a table row shows, in the language the app is drawing in:
/// the figure, a plus where some turns reported none, or the words for
/// free and never-priced.
fn cost_text(bucket: &usage::Bucket) -> String {
    match bucket.cost_usd {
        None => language::capitalized(message("stats.unpriced")),
        Some(cost) if cost == 0. && bucket.unpriced_turns == 0 => {
            language::capitalized(message("stats.free"))
        }
        Some(cost) if bucket.unpriced_turns > 0 => format!("{}+", usage::format_cost(cost)),
        Some(cost) => usage::format_cost(cost),
    }
}

/// The usage line under a table row's name, in the language the app is
/// drawing in: cached, in and out in the TUI's own words.
fn usage_line(bucket: &usage::Bucket) -> String {
    language::fill(
        "stats.usageLine",
        &[
            ("{cached}", &usage::format_count(bucket.cache)),
            ("{input}", &usage::format_count(bucket.input)),
            ("{output}", &usage::format_count(bucket.output)),
        ],
    )
}

/// The heatmap card's width beside the headline card.
const HEATMAP_W: f32 = 340.;

/// The heatmap's own geometry: a cell's size and pitch, shared by the
/// grid, the month labels and the legend. The weekday initials sit in a
/// gutter this wide at the grid's left, and the month labels carry it so
/// they land over the week they name.
const WEEK_LEAD: f32 = CELL + 6.;
const CELL: f32 = 12.;
const PITCH: f32 = 15.;

/// One activity square of the heatmap, graded in quarters of the busiest
/// day of the range, grey for active days outside it. The pointer's rest
/// reads the day and its tokens.
fn heat_cell(cell: &usage::HeatCell, tokens: i64, t: Palette) -> El {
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
        .size(CELL, CELL)
        .radius(3.)
        .fill(fill)
        .help(format!(
            "{} · {}",
            short_date(&cell.day),
            language::fill(
                "stats.tokensOf",
                &[("{count}", &usage::format_count(tokens))]
            ),
        ))
}

/// The heatmap card: the last eighteen weeks as a grid, Monday first, the
/// months labelled where their first week starts, and a less-to-more
/// legend under it.
fn heatmap_card(s: &State, data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let today = usage::today_key(now_ms);
    let weeks = 18;
    let map = usage::heatmap(&data.daily, &today, weeks, s.stats.range);
    let by_day: std::collections::HashMap<&str, i64> = data
        .daily
        .iter()
        .map(|day| (day.day.as_str(), day.tokens))
        .collect();
    let mut months = el().key("heat-months").w_full().h(14.).pl(WEEK_LEAD);
    let mut last_at: Option<usize> = None;
    for (week, month) in &map.month_starts {
        // A label never lands on the one before it: the first weeks of a
        // short month can start closer than the labels read.
        if last_at.is_some_and(|at| *week < at + 3) {
            continue;
        }
        last_at = Some(*week);
        months = months.child(
            el().absolute(WEEK_LEAD + *week as f32 * PITCH, 0.)
                .child(text(month_name(*month)).font(type_::MICRO).color(t.ink_3)),
        );
    }
    // The weekday initials down the left edge, Monday, Wednesday, Friday.
    let mut initials: Vec<El> = Vec::new();
    for (weekday, label) in [(0usize, "M"), (2, "W"), (4, "F")] {
        while initials.len() < weekday {
            initials.push(el().size(CELL, CELL));
        }
        initials.push(
            el().size(CELL, CELL).center().child(
                text(language::desktop(label, WEEKDAYS_ES[weekday]))
                    .font(type_::MICRO)
                    .color(t.ink_3),
            ),
        );
    }
    let weekdays = col()
        .key("heat-weekdays")
        .gap(PITCH - CELL)
        .children(initials);
    let mut grid = col().key("heat-grid").gap(PITCH - CELL);
    for weekday_row in &map.rows {
        let mut grid_row = row().gap(PITCH - CELL);
        for cell in weekday_row {
            grid_row = grid_row.child(match cell {
                Some(cell) => {
                    heat_cell(cell, by_day.get(cell.day.as_str()).copied().unwrap_or(0), t)
                }
                None => el().size(CELL, CELL).radius(3.).fill(Color::TRANSPARENT),
            });
        }
        grid = grid.child(grid_row);
    }
    // The legend: less to more in the accent the grid grades in, and the
    // grey a day outside the range reads.
    let mut legend = row().w_full().items_center().gap(5.);
    legend = legend.child(
        text(language::desktop("Less", "Menos"))
            .font(type_::MICRO)
            .color(t.ink_3),
    );
    for level in 0..=4 {
        legend = legend.child(
            el().size(10., 10.)
                .radius(3.)
                .fill(t.accent.alpha(match level {
                    0 => 0.06,
                    1 => 0.3,
                    2 => 0.55,
                    3 => 0.8,
                    _ => 1.0,
                })),
        );
    }
    legend = legend.child(
        text(language::desktop("More", "Más"))
            .font(type_::MICRO)
            .color(t.ink_3),
    );
    if s.stats.range != StatsRange::All {
        legend = legend
            .child(el().grow(1.))
            .child(el().size(10., 10.).radius(3.).fill(t.ink_disabled))
            .child(
                text(language::desktop(
                    "before this range",
                    "antes de este rango",
                ))
                .font(type_::MICRO)
                .color(t.ink_3),
            );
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
                .radius(radius::LG)
                .fill(t.surface_raised)
                .px(14.)
                .py(14.)
                .gap(10.)
                .child(months)
                .child(row().gap(WEEK_LEAD - CELL).child(weekdays).child(grid))
                .child(legend),
        )
}

/// The chart's columns for a span of days: one a day up to thirty, then
/// wider buckets, so a bar never thins below what a pointer can rest on.
fn chart_columns(span: usize) -> (usize, i64) {
    let columns = span.clamp(1, 30);
    let per_column = (span as f64 / columns as f64).ceil() as i64;
    (columns, per_column)
}

/// The first and last day a chart column gathers: column `at` of
/// `columns`, each `per_column` days wide, ending today.
fn column_days(today: &str, columns: usize, per_column: i64, at: usize) -> (String, String) {
    let last = (columns - 1 - at) as i64 * per_column;
    let first = last + per_column - 1;
    (
        usage::add_days(today, -first).unwrap_or_else(|| today.to_string()),
        usage::add_days(today, -last).unwrap_or_else(|| today.to_string()),
    )
}

/// Tokens per day as stacked columns, one colour a model, with the axis
/// ticks, gridlines, a value under the pointer and the legend the chart
/// carries.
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
    let (columns, per_column) = chart_columns(span);
    let rows = 16usize;
    let plot_h = 160.;
    let unit = plot_h / rows as f32;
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
    let by_day: std::collections::HashMap<&str, i64> = data
        .daily
        .iter()
        .map(|day| (day.day.as_str(), day.tokens))
        .collect();
    let card_inner = width - 72.;
    let axis_w = 40.;
    let avail = (card_inner - axis_w - 8.).max(120.);
    let gap = 8.;
    let bar_w = ((avail - (columns as f32 - 1.) * gap) / columns as f32).min(40.);
    // The plot: gridlines behind, the bars on top of them, both laid out
    // inside one fixed-height area.
    let mut area = el().key("chart-area").w_full().h(plot_h);
    for fraction in [0., 0.5, 1.] {
        let y = (plot_h * (1. - fraction) - 0.5).max(0.);
        area = area.child(el().absolute(0., y).w_full().h(1.).fill(if fraction == 0. {
            t.line_1
        } else {
            t.chart_grid
        }));
    }
    let mut columns_row = row()
        .absolute(0., 0.)
        .w_full()
        .h(plot_h)
        .items_end()
        .justify_between();
    for (at, segments) in bars.iter().enumerate() {
        let (first, last) = column_days(&today, columns, per_column, at);
        let tokens: i64 = (0..per_column)
            .filter_map(|step| {
                let day = usage::add_days(&last, -step)?;
                by_day.get(day.as_str()).copied()
            })
            .sum();
        let mut column = col()
            .key(format!("chart-column-{at}"))
            .w(bar_w)
            .h(plot_h)
            .justify_end()
            .clip_rounded(2.);
        for (key, rows) in segments.iter().rev() {
            column = column.child(el().w_full().h(*rows as f32 * unit).fill(color_of(key)));
        }
        columns_row = columns_row.child(column.help(if per_column > 1 {
            format!(
                "{} – {} · {}",
                short_date(&first),
                short_date(&last),
                language::fill(
                    "stats.tokensOf",
                    &[("{count}", &usage::format_count(tokens))],
                )
            )
        } else {
            format!(
                "{} · {}",
                short_date(&last),
                language::fill(
                    "stats.tokensOf",
                    &[("{count}", &usage::format_count(tokens))],
                )
            )
        }));
    }
    area = area.child(columns_row);
    // The ticks: the peak, its half and zero up the left edge, dates along
    // the bottom, today at the right end.
    let tick = |value: String| {
        text(value)
            .font(type_::MICRO.features("'tnum' 1"))
            .color(t.ink_3)
            .align(rune::Align::End)
    };
    let ticks = col()
        .key("chart-y")
        .w(axis_w)
        .h(plot_h)
        .justify_between()
        .child(tick(usage::format_count(peak)))
        .child(tick(usage::format_count(peak / 2)))
        .child(tick("0".to_string()));
    let mut axis = row().w_full().justify_between().pt(6.);
    for at in [0, columns / 3, (columns * 2) / 3] {
        let (first, _) = column_days(&today, columns, per_column, at);
        axis = axis.child(text(short_date(&first)).font(type_::MICRO).color(t.ink_3));
    }
    axis = axis.child(
        text(message("stats.today"))
            .font(type_::MICRO)
            .color(t.ink_3),
    );
    let mut legend = row().w_full().gap(12.).flex_wrap();
    for (at, bucket) in buckets.iter().enumerate() {
        let color = if bucket.key == usage::OTHER_KEY {
            t.ink_disabled
        } else {
            series_color(at, t)
        };
        legend = legend.child(
            row()
                .items_center()
                .gap(5.)
                .child(el().size(8., 8.).radius(radius::XS).fill(color))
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
    if per_column > 1 {
        head = head.child(
            text(language::fill(
                "stats.chartDays",
                &[("{count}", &per_column.to_string())],
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    }
    col().key("stats-chart").w_full().gap(8.).child(head).child(
        col()
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .px(16.)
            .py(14.)
            .gap(8.)
            .child(
                row()
                    .gap(8.)
                    .child(ticks)
                    .child(el().grow(1.).min_w(0.).child(area)),
            )
            .child(axis)
            .child(legend),
    )
}

/// The by-provider table: mark and name, the usage line under it, then
/// sessions, tokens and cost in columns that line up with their heads.
fn providers_table(data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let head = table_head(
        "stats-providers-head",
        &[
            "",
            message("stats.sessions"),
            language::desktop("Tokens", "Tokens"),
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
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(
                            text(provider_name(&bucket.key))
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            text(usage_line(bucket))
                                .font(type_::SMALL)
                                .color(t.ink_3)
                                .w_full()
                                .wrap(),
                        ),
                )
                .child(table_value(
                    &grouped(bucket.sessions),
                    type_::UI,
                    t.ink_2,
                    44.,
                ))
                .child(table_value(
                    &usage::format_count(bucket.tokens),
                    type_::UI_MEDIUM,
                    t.ink_1,
                    52.,
                ))
                .child(table_value(&cost_text(bucket), type_::UI, t.ink_1, 60.)),
        );
    }
    field::group(
        "stats-providers",
        Some(message("stats.byProvider")),
        None,
        rows,
        theme,
    )
}

/// The by-model table: colour dot, name with the usage line and its share
/// bar under it, then share, tokens and cost in columns.
fn models_table(data: &usage::StatsData, theme: Theme) -> El {
    let t = theme.palette();
    let (buckets, other_count) = usage::top_models(&data.by_model, 4);
    let head = table_head(
        "stats-models-head",
        &[
            "",
            language::desktop("Share", "Cuota"),
            language::desktop("Tokens", "Tokens"),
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
                .child(el().size(8., 8.).radius(radius::XS).fill(color).mt(1.))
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
                            text(usage_line(bucket))
                                .font(type_::SMALL)
                                .color(t.ink_3)
                                .w_full()
                                .wrap(),
                        )
                        .child(
                            // The bar grows to its share of the track, so
                            // a dominant model reads as one.
                            row()
                                .w_full()
                                .h(4.)
                                .radius(radius::FULL)
                                .fill(t.overlay_pressed)
                                .child(
                                    el().h(4.)
                                        .grow((share * 1000.).round() as f32)
                                        .radius(radius::FULL)
                                        .fill(color),
                                )
                                .child(el().h(4.).grow(((1. - share) * 1000.).round() as f32)),
                        ),
                )
                .child(table_value(
                    &format!("{}%", (share * 100.).round()),
                    type_::UI,
                    t.ink_2,
                    36.,
                ))
                .child(table_value(
                    &usage::format_count(bucket.tokens),
                    type_::UI_MEDIUM,
                    t.ink_1,
                    52.,
                ))
                .child(table_value(&cost_text(bucket), type_::UI, t.ink_1, 60.)),
        );
    }
    field::group(
        "stats-models",
        Some(language::desktop("By model", "Por modelo")),
        None,
        rows,
        theme,
    )
}

/// A table's numeric column: one value, right-aligned in a fixed-width
/// column so every row lines up with its head.
fn table_value(value: &str, font: rune::TextStyle, ink: Color, width: f32) -> El {
    row().w(width).justify_end().child(
        text(value)
            .font(font.features("'tnum' 1"))
            .color(ink)
            .wrap(),
    )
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
                    .min_w(0.),
            );
        } else {
            head = head.child(
                row()
                    .w(match at {
                        1 => 44.,
                        2 => 52.,
                        _ => 60.,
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
        .radius(radius::XS)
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

/// The Spanish weekday initials the heatmap's left edge shows, Monday
/// first.
const WEEKDAYS_ES: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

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
mod tests {
    use super::{chart_columns, column_days, cost_text, month_name, usage::Bucket, usage_line};

    #[test]
    fn a_malformed_month_picks_the_nearest_name_instead_of_panicking() {
        assert_eq!(month_name(0), month_name(1));
        assert_eq!(month_name(13), month_name(12));
        assert_eq!(month_name(11), month_name(11));
    }

    #[test]
    fn a_week_is_seven_columns_and_ninety_days_bucket_into_thirty() {
        assert_eq!(chart_columns(7), (7, 1));
        assert_eq!(chart_columns(30), (30, 1));
        assert_eq!(chart_columns(90), (30, 3));
        assert_eq!(chart_columns(45), (30, 2));
    }

    #[test]
    fn a_column_names_the_days_it_gathers() {
        // The last of seven one-day columns is today alone; the oldest of
        // three two-day columns is the first week of the span.
        assert_eq!(
            column_days("2026-12-04", 7, 1, 6),
            ("2026-12-04".to_string(), "2026-12-04".to_string())
        );
        assert_eq!(
            column_days("2026-12-04", 3, 2, 2),
            ("2026-12-03".to_string(), "2026-12-04".to_string())
        );
        assert_eq!(
            column_days("2026-12-04", 3, 2, 0),
            ("2026-11-29".to_string(), "2026-11-30".to_string())
        );
    }

    fn bucket(cost: Option<f64>, unpriced: i64) -> Bucket {
        Bucket {
            key: "m".into(),
            tokens: 10,
            unpriced_turns: unpriced,
            cost_usd: cost,
            ..Bucket::default()
        }
    }

    #[test]
    fn a_row_cost_is_the_figure_a_plus_or_the_missing_words() {
        assert_eq!(cost_text(&bucket(None, 3)), "Unpriced");
        assert_eq!(cost_text(&bucket(Some(0.), 0)), "Free");
        assert_eq!(cost_text(&bucket(Some(0.), 1)), "$0.00+");
        assert_eq!(cost_text(&bucket(Some(2.), 0)), "$2.00");
        moxen_agent_data::language::apply(Some("es-ES"), None);
        assert_eq!(cost_text(&bucket(None, 3)), "Sin precio");
        assert_eq!(cost_text(&bucket(Some(0.), 0)), "Gratis");
        assert_eq!(
            usage_line(&Bucket {
                cache: 2,
                input: 1,
                output: 3,
                ..Bucket::default()
            }),
            "2 en caché · 1 entrada · 3 salida"
        );
        moxen_agent_data::language::apply(Some("en"), None);
        assert_eq!(
            usage_line(&Bucket {
                cache: 2,
                input: 1,
                output: 3,
                ..Bucket::default()
            }),
            "2 cached · 1 in · 3 out"
        );
    }
}
