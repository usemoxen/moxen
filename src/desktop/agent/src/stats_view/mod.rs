//! The Stats screen: the account's own usage, as the server's stats answer
//! carries it — tokens, cost, a day chart by model, the activity heatmap,
//! and the by-provider and by-model tables, over the ranges the TUI offers.

use moxen_agent_data::{
    catalog::{Catalog, CatalogState},
    language::{self, message},
    stats::{self as usage, StatsRange},
};
use moxen_ui::{
    Palette, Theme, controls, field, icons, marks,
    tokens::{self, radius, type_},
};
use rune::{Color, El, ScrollSpec, col, el, icon, row, text};

use crate::State;

/// Everything the screen carries between frames. The numbers come from the
/// app's own source: a live window reads the server's stats answer, a still
/// reads the fixture's (the render harness's `--fixture` flag, the same one the
/// thread fixtures read).
#[derive(Default)]
pub struct Ui {
    pub open: bool,
    pub range: StatsRange,
}

/// Open the popover, with the range the snapshot or the caller asked for.
pub fn open(s: &mut State, range: Option<&str>) {
    s.stats.open = true;
    choose(
        s,
        range.map_or(s.stats.range, |range| match range {
            "7d" => StatsRange::Day7,
            "30d" => StatsRange::Month30,
            _ => StatsRange::All,
        }),
    );
}

/// Show one range: the source reads it, so a live window asks its server and
/// a fixture answers from what it already holds.
fn choose(s: &mut State, range: StatsRange) {
    s.stats.range = range;
    s.source.server_mut().read_stats(range);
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
    // The tables size their columns from what their figures draw, measured in
    // the fonts this frame lays out with. One scope for the whole panel keeps
    // the measurements cached across frames.
    let _fonts = rune::text::with_fonts(tokens::FONTS, tokens::FAMILIES);
    let t = theme.palette();
    // Centred over the window as Settings is, at a height that never follows
    // what the range holds: switching All, 30d and 7d swaps the content in a
    // frame that stays put, instead of shrinking and growing back.
    let width = (w - 48.).clamp(0., 920.);
    let below_bar = (h - crate::TITLEBAR).max(0.);
    let height = (below_bar - 32.).clamp(0., 760.);
    let x = (w - width) / 2.;
    let y = crate::TITLEBAR + (below_bar - height) / 2.;
    let inner = width - 40.;
    let mut panel = col()
        .key("stats-popover")
        .absolute(x, y)
        .w(width)
        .h(height)
        .radius(16.)
        .clip_rounded(16.)
        .role("dialog")
        .label(language::desktop("Stats", "Estadísticas"))
        .fill(t.surface_canvas)
        .focusable(true)
        .no_focus_ring()
        .modal_tx(true, |s: &mut State, _| s.stats.open = false)
        .child(header(s, theme));
    let answer = s.source.server().stats(s.stats.range);
    // The catalog names the providers and models the server only keys.
    let catalog = match s.source.server().catalog() {
        CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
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
        Some(data) => content(s, data, theme, inner, catalog.as_deref()),
    };
    // The frame keeps its height whatever the range holds, so the body may
    // move: its figures and bars spring to the new range's values.
    panel = panel.child(
        col()
            .key("stats-scroll")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(16.)
            .scroll_margin(16.)
            .child(col().w_full().px(20.).py(16.).child(body)),
    );
    let modal = moxen_ui::tokens::Elevation::Modal
        .apply(panel, theme)
        .focus_return("stats");
    let scrim = el()
        .key("stats-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.stats.open = false);
    el().key("stats-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// The panel's own content, once an answer holds something to read.
fn content(
    s: &State,
    data: &usage::StatsData,
    theme: Theme,
    width: f32,
    catalog: Option<&Catalog>,
) -> El {
    let t = theme.palette();
    let mut out = col().key("stats-body").w_full().gap(16.);
    // The whole page: totals and the heatmap side by side, the day chart
    // under them, then the two tables.
    let mut top = row().w_full().gap(16.).items_start();
    top = top.child(col().grow(1.).min_w(0.).child(totals(
        data,
        theme,
        width - HEATMAP_W - 16.,
        catalog,
    )));
    top = top.child(el().w(HEATMAP_W).child(heatmap_card(s, data, theme)));
    out = out.child(top);
    out = out.child(daily_chart(s, data, theme, width, catalog));
    let mut tables = row().w_full().gap(16.).items_start();
    tables = tables
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .child(providers_table(data, theme, catalog)),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .child(models_table(data, theme, catalog)),
        );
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
    // A segmented control: three equal segments on a sunken track and one
    // raised thumb that slides to the range chosen, so the change reads as
    // a move rather than a swap of fills.
    const SEGMENT: f32 = 56.;
    const INSET: f32 = 3.;
    let ranges = [
        (StatsRange::All, "stats.range.all"),
        (StatsRange::Month30, "stats.range.30d"),
        (StatsRange::Day7, "stats.range.7d"),
    ];
    let at = ranges
        .iter()
        .position(|(range, _)| *range == s.stats.range)
        .unwrap_or(0);
    let thumb = el()
        .key("stats-range-thumb")
        .absolute(INSET + at as f32 * SEGMENT, INSET)
        .w(SEGMENT)
        .h(26.)
        .radius(radius::FULL)
        .fill(t.surface_float)
        .border(1., t.line_2)
        .motion(rune::Spring::new(0.22, 0.0));
    let mut modes = row()
        .key("stats-ranges")
        .role("tablist")
        .padding(INSET)
        .radius(radius::FULL)
        .fill(t.surface_sunk)
        .border(1., t.line_1)
        .child(thumb);
    for (range, key) in ranges {
        let chosen = s.stats.range == range;
        modes = modes.child(
            controls::button(
                row().w(SEGMENT).h(26.).center().radius(radius::FULL),
                &format!("stats-range-{}", range.wire()),
                message(key),
                t,
            )
            .role("tab")
            .checked(chosen)
            .fill(Color::TRANSPARENT)
            .hover_fill(Color::TRANSPARENT)
            .on_press(move |s: &mut State| choose(s, range))
            .child(
                text(message(key))
                    .font(type_::UI_MEDIUM.features("'tnum' 1"))
                    .color(if chosen { t.ink_1 } else { t.ink_3 }),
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
fn totals(data: &usage::StatsData, theme: Theme, width: f32, catalog: Option<&Catalog>) -> El {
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
            data.favorite_model
                .as_deref()
                .map(|key| model_label(key, catalog))
                .unwrap_or_else(|| "—".into()),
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
                    // A model id or a number reads on one line: cut with an
                    // ellipsis rather than broken at one of its hyphens.
                    text(value.as_str())
                        .font(type_::UI_MEDIUM.features("'tnum' 1"))
                        .color(t.ink_1)
                        .w_full()
                        .truncate()
                        .help_when_truncated(value.as_str()),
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
fn daily_chart(
    s: &State,
    data: &usage::StatsData,
    theme: Theme,
    width: f32,
    catalog: Option<&Catalog>,
) -> El {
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
                    text(bucket_label(bucket, other_count, catalog))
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
fn providers_table(data: &usage::StatsData, theme: Theme, catalog: Option<&Catalog>) -> El {
    let t = theme.palette();
    let buckets: Vec<&usage::Bucket> = data
        .by_provider
        .iter()
        .filter(|bucket| bucket.tokens > 0)
        .collect();
    let sessions: Vec<String> = buckets
        .iter()
        .map(|bucket| grouped(bucket.sessions))
        .collect();
    let tokens: Vec<String> = buckets
        .iter()
        .map(|bucket| usage::format_count(bucket.tokens))
        .collect();
    let costs: Vec<String> = buckets.iter().map(|bucket| cost_text(bucket)).collect();
    let widths = numeric_columns(
        [
            message("stats.sessions"),
            language::desktop("Tokens", "Tokens"),
            message("stats.cost"),
        ],
        [
            (&sessions, type_::UI),
            (&tokens, type_::UI_MEDIUM),
            (&costs, type_::UI),
        ],
    );
    let head = table_head(
        "stats-providers-head",
        &[
            "",
            message("stats.sessions"),
            language::desktop("Tokens", "Tokens"),
            message("stats.cost"),
        ],
        widths,
        t,
    );
    let mut rows = vec![head];
    for (at, bucket) in buckets.iter().enumerate() {
        let label = provider_label(&bucket.key, catalog);
        let detail = usage_line(bucket);
        rows.push(
            row()
                .key(format!("stats-provider-{}", bucket.key))
                .w_full()
                .items_center()
                .gap(10.)
                .px(16.)
                .py(10.)
                .child(provider_tile(&bucket.key, &label, t))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(
                            text(label.as_str())
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .truncate()
                                .help_when_truncated(label.as_str()),
                        )
                        .child(
                            text(detail.as_str())
                                .font(type_::SMALL)
                                .color(t.ink_3)
                                .truncate()
                                .help_when_truncated(detail.as_str()),
                        ),
                )
                .child(table_value(&sessions[at], type_::UI, t.ink_2, widths[0]))
                .child(table_value(
                    &tokens[at],
                    type_::UI_MEDIUM,
                    t.ink_1,
                    widths[1],
                ))
                .child(table_value(&costs[at], type_::UI, t.ink_1, widths[2])),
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
fn models_table(data: &usage::StatsData, theme: Theme, catalog: Option<&Catalog>) -> El {
    let t = theme.palette();
    let (buckets, other_count) = usage::top_models(&data.by_model, 4);
    let shares: Vec<String> = buckets
        .iter()
        .map(|bucket| format!("{}%", (bucket.share.clamp(0., 1.) * 100.).round()))
        .collect();
    let tokens: Vec<String> = buckets
        .iter()
        .map(|bucket| usage::format_count(bucket.tokens))
        .collect();
    let costs: Vec<String> = buckets.iter().map(cost_text).collect();
    let widths = numeric_columns(
        [
            language::desktop("Share", "Cuota"),
            language::desktop("Tokens", "Tokens"),
            message("stats.cost"),
        ],
        [
            (&shares, type_::UI),
            (&tokens, type_::UI_MEDIUM),
            (&costs, type_::UI),
        ],
    );
    let head = table_head(
        "stats-models-head",
        &[
            "",
            language::desktop("Share", "Cuota"),
            language::desktop("Tokens", "Tokens"),
            message("stats.cost"),
        ],
        widths,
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
        let label = bucket_label(bucket, other_count, catalog);
        let detail = usage_line(bucket);
        rows.push(
            row()
                .key(format!("stats-model-{}", bucket.key))
                .w_full()
                .items_center()
                .gap(10.)
                .px(16.)
                .py(10.)
                .child(el().size(8., 8.).radius(radius::XS).fill(color).mt(1.))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(4.)
                        .child(
                            text(label.as_str())
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_1)
                                .truncate()
                                .help_when_truncated(label.as_str()),
                        )
                        .child(
                            text(detail.as_str())
                                .font(type_::SMALL)
                                .color(t.ink_3)
                                .truncate()
                                .help_when_truncated(detail.as_str()),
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
                .child(table_value(&shares[at], type_::UI, t.ink_2, widths[0]))
                .child(table_value(
                    &tokens[at],
                    type_::UI_MEDIUM,
                    t.ink_1,
                    widths[1],
                ))
                .child(table_value(&costs[at], type_::UI, t.ink_1, widths[2])),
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

/// A table's numeric column: one value, right-aligned in a column wide
/// enough for it, so every row lines up with its head and no figure reaches
/// into the column beside it.
fn table_value(value: &str, font: rune::TextStyle, ink: Color, width: f32) -> El {
    row().w(width).justify_end().child(
        text(value)
            .font(font.features("'tnum' 1"))
            .color(ink)
            .nowrap(),
    )
}

/// A table's own head row: the first label grows, the rest keep the widths
/// their column's values measured.
fn table_head(key: &str, labels: &[&str], widths: [f32; 3], t: Palette) -> El {
    let mut head = row()
        .key(key)
        .w_full()
        .items_center()
        .gap(10.)
        .px(16.)
        .py(8.);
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
                    .w(widths[at - 1])
                    .justify_end()
                    .child(text(*label).font(type_::SMALL).color(t.ink_3).nowrap()),
            );
        }
    }
    head
}

/// The air a numeric column keeps past its widest head or figure.
const COLUMN_PAD: f32 = 2.;

/// How wide `value` draws in `font`, measured with the fonts the window lays
/// out with, so a column sized from it is the width the row really draws.
/// Callers of the table builders hold [`rune::text::with_fonts`] open on the
/// app's own fonts.
fn text_width(value: &str, font: rune::TextStyle) -> f32 {
    rune::text::measure(value, &[], font, None).0
}

/// A numeric column's width: whichever of its head and its widest figure
/// needs the most room, plus a little, so figures never touch.
fn column_width(
    head: &str,
    head_font: rune::TextStyle,
    values: &[String],
    font: rune::TextStyle,
) -> f32 {
    let mut width = text_width(head, head_font);
    for value in values {
        width = width.max(text_width(value, font));
    }
    (width + COLUMN_PAD).ceil()
}

/// A table's three numeric columns, each measured from the values it holds:
/// the heads draw in the small face, the figures in their own.
fn numeric_columns(heads: [&str; 3], columns: [(&[String], rune::TextStyle); 3]) -> [f32; 3] {
    let [
        (first, first_font),
        (second, second_font),
        (third, third_font),
    ] = columns;
    [
        column_width(heads[0], type_::SMALL, first, first_font),
        column_width(heads[1], type_::SMALL, second, second_font),
        column_width(heads[2], type_::SMALL, third, third_font),
    ]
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

/// The provider's mark, or its monogram, as the settings pages draw it. The
/// kind that carries the mark is the provider a profile id belongs to, so
/// `opencode/opencode-go` draws OpenCode's mark rather than its own id in an
/// 18-point box.
fn provider_tile(kind: &str, label: &str, t: Palette) -> El {
    let family = provider_family_of(kind);
    if let Some(mark) = marks::mark(family) {
        return el()
            .size(18., 18.)
            .center()
            .child(icon(mark, 17.).color(marks::color(family, t)));
    }
    let mono = match marks::monogram(family) {
        Some(mono) => mono.to_string(),
        None => initials(label),
    };
    el().size(18., 18.)
        .center()
        .radius(radius::XS)
        .fill(t.overlay_hover)
        .child(
            text(mono)
                .font(type_::MICRO)
                .color(marks::color(family, t))
                .truncate(),
        )
}

/// Two letters at most, the size an 18-point tile holds: the initials of a
/// name's words, or its first letter alone.
fn initials(label: &str) -> String {
    let mut out = String::new();
    for word in label.split(|c: char| !c.is_alphanumeric()) {
        let Some(first) = word.chars().next() else {
            continue;
        };
        out.extend(first.to_uppercase());
        if out.chars().count() == 2 {
            break;
        }
    }
    if out.is_empty() {
        "—".to_string()
    } else {
        out
    }
}

/// The provider id a bucket key belongs to: `harness/modelstudio` is a
/// Harness profile, `opencode` is itself.
fn provider_family_of(kind: &str) -> &str {
    kind.split('/').next().unwrap_or(kind)
}

/// A provider's short name, as the app's pickers and settings write it: the
/// family's own name, spelled the way a person reads it.
fn provider_family(head: &str) -> String {
    match head {
        "claude" | "claudeAgent" => "Claude".into(),
        "codex" => "Codex".into(),
        "chatgpt" => "ChatGPT".into(),
        "antigravity" | "agy" => "Antigravity".into(),
        "vibe" => "Mistral Vibe".into(),
        "opencode" => "OpenCode".into(),
        "harness" => "Harness".into(),
        "acp" => "ACP".into(),
        other => language::capitalized(other),
    }
}

/// A provider bucket key as a person reads it: the app's short name for a
/// provider it knows, the server's own display name for a profile it names,
/// and otherwise the provider with its profile beside it, as `Harness ·
/// modelstudio`. The catalog is the source of the display name, the same one
/// the settings pages and the TUI's stats modal read.
fn provider_label(kind: &str, catalog: Option<&Catalog>) -> String {
    match kind {
        "claude" | "claudeAgent" | "codex" | "chatgpt" | "antigravity" | "agy" | "vibe"
        | "opencode" | "opencode/opencode" => return provider_family(provider_family_of(kind)),
        "opencode/opencode-go" => return "OpenCode Go".into(),
        _ => {}
    }
    let named = catalog.and_then(|catalog| {
        catalog
            .providers
            .iter()
            .find(|provider| provider.instance == kind)
            .map(|provider| provider.name.trim())
            .filter(|name| !name.is_empty())
    });
    if let Some(name) = named {
        return name.to_string();
    }
    match kind.split_once('/') {
        Some((head, tail)) if !tail.is_empty() => format!("{} · {}", provider_family(head), tail),
        _ => provider_family(kind),
    }
}

/// A model's own name: the name the catalog gives it when it has one.
///
/// A stats bucket keeps the model id a turn reported, which can carry the
/// provider's own prefix (`claude-sonnet-5-5`) or a route the catalog slugs
/// (`anthropic/claude-sonnet-5-5`), so an id matches a slug exactly, the
/// slug's last segment, or the end of a slug at a `-`. An id no model claims
/// is its own name.
fn model_label(key: &str, catalog: Option<&Catalog>) -> String {
    let Some(catalog) = catalog else {
        return key.to_string();
    };
    let named: Vec<(&str, &str)> = catalog
        .providers
        .iter()
        .flat_map(|provider| provider.models.iter())
        .map(|model| (model.slug.as_str(), model.name.trim()))
        .filter(|(_, name)| !name.is_empty())
        .collect();
    fn tail(slug: &str) -> &str {
        slug.rsplit('/').next().unwrap_or(slug)
    }
    if let Some((_, name)) = named.iter().find(|(slug, _)| *slug == key) {
        return (*name).to_string();
    }
    if let Some((_, name)) = named.iter().find(|(slug, _)| tail(slug) == key) {
        return (*name).to_string();
    }
    if let Some((_, name)) = named.iter().find(|(slug, _)| {
        let tail = tail(slug);
        tail.len() >= 4
            && key.ends_with(tail)
            && key.as_bytes().get(key.len() - tail.len() - 1) == Some(&b'-')
    }) {
        return (*name).to_string();
    }
    key.to_string()
}

/// The words a table row shows for its bucket: the catalog's name for a
/// model, the gathered rows' own words, or the id itself.
fn bucket_label(bucket: &usage::Bucket, other_count: usize, catalog: Option<&Catalog>) -> String {
    match bucket.key.as_str() {
        usage::OTHER_KEY | "unknown" => bucket.model_name(other_count),
        key => model_label(key, catalog),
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
    use moxen_ui::{marks, tokens::type_};

    use super::{
        bucket_label, chart_columns, column_days, column_width, cost_text, initials, model_label,
        month_name, numeric_columns, provider_family_of, provider_label, text_width, usage::Bucket,
        usage_line,
    };

    /// A catalog as the server answers `getConfig`, for the names the tables
    /// read off it.
    fn catalog(config: serde_json::Value) -> moxen_agent_data::catalog::Catalog {
        moxen_agent_data::catalog::Catalog::from_config(&config).expect("a catalog")
    }

    /// The figures the live run reported: costs in the thousands, counts past
    /// a billion, and a provider nobody priced.
    fn crowded_costs() -> Vec<String> {
        ["$2442.71+", "$1900.79+", "$1320.94+", "Unpriced"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// The old fixed cost column was 60 points, and "$2442.71+" draws wider
    /// than that at the body size: the two figures ran together as
    /// "11.5B$2442.71+".
    #[test]
    fn a_figure_wider_than_a_fixed_column_gets_its_own_room() {
        let costs = crowded_costs();
        let width = column_width("Cost", type_::SMALL, &costs, type_::UI);
        assert!(
            width > 60.,
            "the cost column needs {width} points, not the 60 a fixed column kept"
        );
        for cost in &costs {
            assert!(
                width >= text_width(cost, type_::UI),
                "{cost} would draw past its {width}-point column"
            );
        }
    }

    /// Every numeric column is as wide as the widest of its head and its
    /// figures, which is what keeps two columns from ever sharing a point.
    #[test]
    fn a_numeric_column_fits_its_head_and_its_widest_figure() {
        let heads = ["Sessions", "Tokens", "Cost"];
        let sessions = vec!["1,443".to_string(), "185".to_string()];
        let tokens = vec!["11.5B".to_string(), "588k".to_string()];
        let costs = crowded_costs();
        let widths = numeric_columns(
            heads,
            [
                (&sessions, type_::UI),
                (&tokens, type_::UI_MEDIUM),
                (&costs, type_::UI),
            ],
        );
        for (at, values) in [&sessions, &tokens, &costs].iter().enumerate() {
            assert!(
                widths[at] >= text_width(heads[at], type_::SMALL),
                "{} needs room for its head",
                heads[at]
            );
            for value in values.iter() {
                assert!(
                    widths[at] >= text_width(value, type_::UI),
                    "{value} would draw past its {}-point column",
                    widths[at]
                );
            }
        }
    }

    /// Three measured columns and their gaps still leave a half-width table
    /// a name column to draw in.
    #[test]
    fn measured_columns_still_leave_a_name_its_room() {
        let costs = crowded_costs();
        let sessions = vec!["1,443".to_string()];
        let tokens = vec!["11.5B".to_string()];
        let widths = numeric_columns(
            ["Sessions", "Tokens", "Cost"],
            [
                (&sessions, type_::UI),
                (&tokens, type_::UI_MEDIUM),
                (&costs, type_::UI),
            ],
        );
        // An 880-point popover: 20 points of padding each side, a 16-point
        // gap between the two tables, 16 points of card padding each side,
        // then the marker and its gap ahead of the name.
        let table = (880. - 40. - 16.) / 2. - 32.;
        let taken = widths[0] + widths[1] + widths[2] + 3. * 10. + 18. + 10.;
        assert!(
            table - taken > 80.,
            "a name column keeps {} points of a {table}-point table",
            table - taken
        );
    }

    #[test]
    fn a_provider_reads_by_its_short_name_or_by_its_own_profile() {
        assert_eq!(provider_label("claude", None), "Claude");
        assert_eq!(provider_label("claudeAgent", None), "Claude");
        assert_eq!(provider_label("vibe", None), "Mistral Vibe");
        assert_eq!(provider_label("opencode/opencode", None), "OpenCode");
        assert_eq!(provider_label("opencode/opencode-go", None), "OpenCode Go");
        assert_eq!(
            provider_label("harness/modelstudio", None),
            "Harness · modelstudio"
        );
        assert_eq!(provider_label("acp/local-agent", None), "ACP · local-agent");
        assert_eq!(provider_label("harness", None), "Harness");
        assert_eq!(provider_label("zai", None), "Zai");
    }

    #[test]
    fn a_display_name_the_server_sends_names_its_profile() {
        let catalog = catalog(serde_json::json!({"providers": [
            {"instanceId": "harness/modelstudio", "driver": "harness",
             "displayName": "Model Studio", "models": []},
            {"instanceId": "zai", "driver": "harness", "displayName": "Z.ai", "models": []},
            {"instanceId": "claudeAgent", "driver": "claudeAgent",
             "displayName": "Claude Code", "models": []},
        ]}));
        assert_eq!(
            provider_label("harness/modelstudio", Some(&catalog)),
            "Model Studio"
        );
        assert_eq!(provider_label("zai", Some(&catalog)), "Z.ai");
        // A provider the app already names keeps the short name its pickers
        // and settings draw.
        assert_eq!(provider_label("claude", Some(&catalog)), "Claude");
        // A profile the catalog does not list still reads as one.
        assert_eq!(
            provider_label("harness/colab", Some(&catalog)),
            "Harness · colab"
        );
    }

    #[test]
    fn the_tile_draws_the_providers_own_glyph_and_two_letters_at_most() {
        // A profile draws its provider's mark, not its whole id in an
        // 18-point box.
        assert_eq!(provider_family_of("opencode/opencode-go"), "opencode");
        assert!(marks::mark(provider_family_of("opencode/opencode-go")).is_some());
        assert_eq!(provider_family_of("harness/modelstudio"), "harness");
        assert!(marks::monogram(provider_family_of("harness/modelstudio")).is_some());
        assert_eq!(initials("Harness · modelstudio"), "HM");
        assert_eq!(initials("ACP · local-agent"), "AL");
        assert_eq!(initials("Zai"), "Z");
        assert_eq!(initials(""), "—");
        for label in ["Harness · modelstudio", "a-very-long-profile-name"] {
            assert!(
                initials(label).chars().count() <= 2,
                "{label} initials overflow the tile"
            );
        }
    }

    #[test]
    fn a_model_reads_by_the_name_the_catalog_gives_it() {
        let catalog = catalog(serde_json::json!({"providers": [
            {"instanceId": "opencode", "driver": "opencode", "displayName": "OpenCode",
             "models": [{"slug": "anthropic/claude-sonnet-5-5", "name": "Claude Sonnet 5.5"}]},
            {"instanceId": "claudeAgent", "driver": "claudeAgent", "displayName": "Claude Code",
             "models": [{"slug": "sonnet-5-5", "name": "Sonnet 5.5"}]},
        ]}));
        // The route OpenCode slugs, the id Claude Code reports, and the slug
        // itself all find their model's name.
        assert_eq!(
            model_label("claude-sonnet-5-5", Some(&catalog)),
            "Claude Sonnet 5.5"
        );
        assert_eq!(model_label("sonnet-5-5", Some(&catalog)), "Sonnet 5.5");
        // A model no catalog lists keeps its id.
        assert_eq!(model_label("zai-glm-5-3", Some(&catalog)), "zai-glm-5-3");
        assert_eq!(model_label("claude-sonnet-5-5", None), "claude-sonnet-5-5");
        // The gathered rows keep the app's own words for them.
        assert_eq!(
            bucket_label(
                &Bucket {
                    key: "unknown".into(),
                    ..Bucket::default()
                },
                0,
                Some(&catalog)
            ),
            "unknown model"
        );
        assert_eq!(
            bucket_label(
                &Bucket {
                    key: "*other".into(),
                    ..Bucket::default()
                },
                35,
                Some(&catalog)
            ),
            "35 other models"
        );
    }

    /// The app over the fixtures, drawn headless the way the window draws
    /// it: the same view, poll and keys.
    fn app(width: f32, height: f32) -> rune::Runtime<crate::State> {
        let mut rt = rune::Runtime::new(
            crate::State::default(),
            crate::view,
            (width, height),
            rune::Env::new(true, 2.),
        );
        rt.text = rune::text::TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
        rt.poll = Some(crate::poll);
        rt.on_key = Some(crate::key);
        rt.frame(0.);
        rt
    }

    /// The popover's page scrolls: on a short window the tables sit past its
    /// bottom, the wheel moves them into view, and the card ends with its own
    /// padding rather than a row cut off against the edge.
    #[test]
    fn the_wheel_over_the_popover_reaches_its_last_rows() {
        let mut rt = app(1200., 700.);
        rt.update(|s, _| super::open(s, None));
        // Long enough for the panel's entrance to settle.
        for _ in 0..90 {
            rt.frame(1. / 60.);
        }
        let (viewport, _) = rt.presented("stats-scroll").expect("the scroll area");
        let (body, _) = rt.presented("stats-body").expect("the page");
        assert!(
            body[3] > viewport[3] + 100.,
            "the page is taller than the popover: {} in {}",
            body[3],
            viewport[3]
        );
        let x = viewport[0] + viewport[2] / 2.;
        let y = viewport[1] + viewport[3] / 2.;
        let before = rt.presented("stats-provider-claude").expect("a row").0[1];
        rt.wheel(x, y, -400.);
        for _ in 0..40 {
            rt.frame(1. / 60.);
        }
        let after = rt.presented("stats-provider-claude").expect("a row").0[1];
        assert!(
            after < before - 100.,
            "the wheel scrolls the popover: row y {before} -> {after}"
        );
        // Past the end, the last of the page stops clear of the card's edge.
        for _ in 0..8 {
            rt.wheel(x, y, -400.);
            for _ in 0..30 {
                rt.frame(1. / 60.);
            }
        }
        let (body, _) = rt.presented("stats-body").expect("the page");
        let gap = (viewport[1] + viewport[3]) - (body[1] + body[3]);
        assert!(
            (16. ..=24.).contains(&gap),
            "the card leaves {gap} points under the page's end"
        );
    }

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
