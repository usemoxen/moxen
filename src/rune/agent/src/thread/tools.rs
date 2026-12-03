//! Tool calls: one collapsible group per run, and inside it one row per
//! call, with the output, the diff or the thought it produced.

use moxen_ui::{
    Theme, controls, icons,
    tokens::{radius, type_},
};
use rune::{Color, El, TextStyle, col, el, icon, row, text};

use crate::state::State;

use super::blocks::{DiffLine, Kind, Step};
use super::words;

/// How many lines of an output an opened step shows before "Show all".
const SNIPPET: usize = 12;
/// The most a step shows even when the reader asked for everything.
const WHOLE: usize = 240;

/// A run of tool calls: a summary row, and its steps once opened.
pub fn group(s: &State, theme: Theme, key: &str, steps: &[Step], column: f32) -> El {
    let open = s.thread.is_open(key);
    let running = steps.iter().any(|step| step.running);
    let failed = steps.iter().any(|step| step.failed);
    let head = head(theme, key, steps, open, running, failed);
    let mut block = col().key(key).w_full().py(6.).gap(2.).child(head);
    if open {
        match steps {
            // A group of one call has no list of its own: its head is its row,
            // so opening it shows the output under that row.
            [step] => {
                if !step.output.is_empty() {
                    block = block.child(detail(s, theme, step, column));
                }
            }
            _ => {
                let mut list = col().w_full().gap(1.).pb(4.);
                for step in steps {
                    list = list.child(step_row(s, theme, step, column));
                }
                block = block.child(list);
            }
        }
    }
    block
}

/// The one line a collapsed group shows. A group of one call reads as that
/// call; a longer run reads as what it did.
fn head(theme: Theme, key: &str, steps: &[Step], open: bool, running: bool, failed: bool) -> El {
    let t = theme.palette();
    let chevron = if open { &icons::DOWN } else { &icons::RIGHT };
    let mut line = row()
        .w_full()
        .h(30.)
        .px(2.)
        .items_center()
        .gap(8.)
        .child(icon(chevron, 14.).color(t.ink_3));
    if let [step] = steps {
        line = line
            .child(glyph(theme, step.kind, step.running, step.failed, 15.))
            .child(text(step.kind.verb()).font(type_::UI).color(t.ink_2))
            .child(
                text(step.target())
                    .font(if step.kind == Kind::Thought {
                        type_::UI.italic()
                    } else {
                        type_::CODE_UI
                    })
                    .color(if step.kind == Kind::Thought {
                        t.ink_2
                    } else {
                        t.ink_1
                    })
                    .truncate(),
            );
    } else {
        line = line.child(
            text(summary(steps))
                .font(type_::UI)
                .color(if failed { t.state_fail_ink } else { t.ink_2 })
                .truncate(),
        );
    }
    line = line.child(el().grow(1.));
    if let [step] = steps
        && let Some((added, removed)) = diffstat(&step.meta)
    {
        line = line.child(
            text(format!("+{added}"))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.diff_add),
        );
        if removed > 0 {
            line = line.child(
                text(format!("−{removed}"))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.diff_del),
            );
        }
    }
    let meta = match steps {
        [step] => match diffstat(&step.meta) {
            Some(_) => String::new(),
            None => step.meta.clone(),
        },
        _ => duration(steps).unwrap_or_default(),
    };
    if !meta.is_empty() {
        line = line.child(
            text(meta)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(if running { t.accent_ink } else { t.ink_3 }),
        );
    }
    let own_key = key.to_string();
    controls::button(line, &own_key, words::thought(), t)
        .radius(radius::SM)
        .hover_fill(t.overlay_hover)
        .expanded(open)
        .on_press({
            let key = key.to_string();
            move |s: &mut State| s.thread.toggle(&key)
        })
}

/// One call inside an open group: its row, and its detail if it is open.
fn step_row(s: &State, theme: Theme, step: &Step, column: f32) -> El {
    let t = theme.palette();
    let open = s.thread.is_open(&step.key);
    let has_detail = !step.output.is_empty();
    let verb = row()
        .w(64.)
        .child(text(step.kind.verb()).font(type_::UI).color(t.ink_2));
    let mut line = row()
        .key(&step.key)
        .w_full()
        .min_h(28.)
        .px(2.)
        .items_center()
        .gap(8.)
        .child(el().w(18.).items_center().child(glyph(
            theme,
            step.kind,
            step.running,
            step.failed,
            14.,
        )))
        .child(verb)
        .child(
            text(step.target())
                .font(if step.kind == Kind::Thought {
                    type_::UI.italic()
                } else {
                    type_::CODE_UI
                })
                .color(if step.kind == Kind::Thought {
                    t.ink_2
                } else {
                    t.ink_1
                })
                .truncate(),
        )
        .child(el().grow(1.));
    if let Some((added, removed)) = diffstat(&step.meta) {
        line = line.child(
            text(format!("+{added}"))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.diff_add),
        );
        if removed > 0 {
            line = line.child(
                text(format!("−{removed}"))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.diff_del),
            );
        }
    } else if !step.meta.is_empty() {
        line = line.child(
            text(step.meta.clone())
                .font(type_::SMALL.features("'tnum' 1"))
                .color(if step.running { t.accent_ink } else { t.ink_3 }),
        );
    }
    if has_detail {
        line =
            line.child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 13.).color(t.ink_3));
    }
    let mut block = col().w_full().child(
        controls::button(line, &step.key, &step.summary, t)
            .radius(radius::SM)
            .hover_fill(t.overlay_hover)
            .disabled(!has_detail)
            .expanded(open)
            .on_press({
                let key = step.key.clone();
                move |s: &mut State| s.thread.toggle(&key)
            }),
    );
    if open && has_detail {
        block = block.child(detail(s, theme, step, column));
    }
    block
}

/// What a step produced: a diff, a thought, or plain output.
fn detail(s: &State, theme: Theme, step: &Step, column: f32) -> El {
    let t = theme.palette();
    let full = s.thread.is_full(&step.key);
    // A read's output opens with the `42 lines · path` header its row already
    // shows, so the detail starts at the file itself.
    let body = match step.kind {
        Kind::Read | Kind::Search => {
            step.output
                .split_once('\n')
                .map_or(step.output.as_str(), |(first, rest)| {
                    if first.contains(" lines · ") || first.contains(" lines") {
                        rest
                    } else {
                        step.output.as_str()
                    }
                })
        }
        _ => step.output.as_str(),
    };
    let lines: Vec<&str> = body.lines().collect();
    let shown = if full {
        lines.len().min(WHOLE)
    } else {
        lines.len().min(SNIPPET)
    };
    let mut body = col().w_full().gap(0.);
    if let Some(diff) = step.diff() {
        let mut list = col().w_full().py(4.);
        for line in diff {
            list = list.child(diff_line(theme, &line));
        }
        body = body.child(
            col()
                .w_full()
                .radius(radius::MD)
                .fill(t.surface_sunk)
                .border(1., t.line_1)
                .clip_rounded(radius::MD)
                .child(list),
        );
    } else if step.kind == Kind::Thought {
        body = body.child(
            col()
                .w_full()
                .pl(12.)
                .border_sides([0., 2., 0., 0.], t.line_2)
                .child(
                    text(lines[..shown].join("\n"))
                        .font(type_::UI.italic())
                        .color(t.ink_2)
                        .selectable(true),
                ),
        );
    } else {
        let mut boxed = col()
            .w_full()
            .radius(radius::MD)
            .fill(t.surface_sunk)
            .border(1., t.line_1)
            .padding(10.)
            .gap(6.)
            .clip_rounded(radius::MD)
            .child(
                text(lines[..shown].join("\n"))
                    .font(type_::CODE_UI)
                    .color(t.ink_2)
                    .selectable(true),
            );
        if lines.len() > shown {
            boxed = boxed.child(
                controls::button(
                    row().h(22.).px(6.).items_center(),
                    "show-all",
                    words::collapse(),
                    t,
                )
                .radius(radius::XS)
                .hover_fill(t.overlay_hover)
                .on_press({
                    let key = step.key.clone();
                    move |s: &mut State| s.thread.show_all(&key)
                })
                .child(
                    text(words::show_all(lines.len()))
                        .font(type_::SMALL)
                        .color(t.accent_ink),
                ),
            );
        }
        body = body.child(boxed);
    }
    let _ = column;
    row()
        .w_full()
        .pl(26.)
        .border_sides([2., 0., 0., 0.], t.line_1)
        .child(body.pl(10.).w_full())
}
/// One line of a diff: its gutter number, its sign, and the text.
fn diff_line(theme: Theme, line: &DiffLine) -> El {
    let t = theme.palette();
    if line.hunk {
        return row().w_full().px(10.).py(2.).child(
            text(&line.text)
                .font(type_::CODE_UI)
                .color(t.ink_3)
                .truncate(),
        );
    }
    let fill = if line.added {
        t.diff_add_soft
    } else if line.removed {
        t.diff_del_soft
    } else {
        Color::TRANSPARENT
    };
    row()
        .w_full()
        .px(10.)
        .items_center()
        .gap(6.)
        .fill(fill)
        .child(
            text(&line.number)
                .font(type_::CODE_UI)
                .color(t.ink_3)
                .w(28.)
                .justify_end(),
        )
        .child(
            text(line.sign)
                .font(type_::CODE_UI)
                .color(if line.added {
                    t.diff_add
                } else if line.removed {
                    t.diff_del
                } else {
                    t.ink_3
                })
                .w(10.),
        )
        .child(
            text(&line.text)
                .font(type_::CODE_UI)
                .color(t.ink_1)
                .truncate(),
        )
}

/// The glyph of a call, by what it did, in its state's colour.
fn glyph(theme: Theme, kind: Kind, running: bool, failed: bool, size: f32) -> El {
    let t = theme.palette();
    if running {
        return controls::Status::Running.glyph(size, t);
    }
    if failed {
        return controls::Status::Failed.glyph(size, t);
    }
    match kind {
        Kind::Command => icon(&crate::glyphs::TERMINAL, size).color(kind.ink(t)),
        Kind::Read | Kind::Search => icon(&crate::glyphs::FILE, size).color(kind.ink(t)),
        Kind::Edit => icon(&icons::EDIT, size).color(kind.ink(t)),
        Kind::Created => icon(&crate::glyphs::FILE_PLUS, size).color(kind.ink(t)),
        Kind::Thought => text("✻".to_string())
            .font(TextStyle {
                size: 15.,
                ..type_::UI
            })
            .color(t.ink_3),
        Kind::Tool => icon(&crate::glyphs::BOLT, size).color(kind.ink(t)),
    }
}

/// What a run of calls did, in one sentence: `Read 2 files, searched once,
/// thought for 6s`.
pub fn summary(steps: &[Step]) -> String {
    let count = |kind: Kind| steps.iter().filter(|step| step.kind == kind).count();
    let (reads, searches) = (count(Kind::Read), count(Kind::Search));
    let (edits, creates) = (count(Kind::Edit), count(Kind::Created));
    let (commands, thoughts) = (count(Kind::Command), count(Kind::Thought));
    let mut parts: Vec<String> = vec![];
    if reads > 0 {
        parts.push(if reads == 1 {
            words::one_file().to_string()
        } else {
            words::read_files(reads)
        });
    }
    if searches > 0 {
        parts.push(match searches {
            1 => words::searched_once().to_string(),
            2 => words::searched_twice().to_string(),
            n => words::searched_times(n),
        });
    }
    if creates > 0 {
        parts.push(if creates == 1 {
            words::created_one().to_string()
        } else {
            words::created_files(creates)
        });
    }
    if edits > 0 {
        parts.push(if edits == 1 {
            words::edited_one().to_string()
        } else {
            words::edited_files(edits)
        });
    }
    if commands > 0 {
        parts.push(if commands == 1 {
            words::ran_one().to_string()
        } else {
            words::ran_commands(commands)
        });
    }
    if thoughts > 0 {
        let took = thought_ms(steps);
        parts.push(match took {
            Some(ms) => words::thought_for(&moxen_agent_data::transcript::duration(ms)),
            None => words::thought_once().to_string(),
        });
    }
    let others = count(Kind::Tool);
    if others > 0 {
        parts.push(if others == 1 {
            words::called_one().to_string()
        } else {
            words::called_tools(others)
        });
    }
    let mut sentence = parts.join(", ");
    if let Some(first) = sentence.get(0..1) {
        let upper = first.to_uppercase();
        sentence.replace_range(0..1, &upper);
    }
    sentence
}

/// How long a run took, added up from its steps' own times.
pub fn duration(steps: &[Step]) -> Option<String> {
    let ms: i64 = steps.iter().filter_map(|step| millis(&step.meta)).sum();
    (ms > 0).then(|| moxen_agent_data::transcript::duration(ms))
}

/// A thought's own time, for the summary line.
fn thought_ms(steps: &[Step]) -> Option<i64> {
    let ms: i64 = steps
        .iter()
        .filter(|step| step.kind == Kind::Thought)
        .filter_map(|step| millis(&step.meta))
        .sum();
    (ms > 0).then_some(ms)
}

/// `1.2s`, `45s`, `3m 05s` and `400ms` back to milliseconds.
fn millis(meta: &str) -> Option<i64> {
    let meta = meta.trim();
    if let Some(ms) = meta.strip_suffix("ms") {
        return ms.parse::<f64>().ok().map(|v| v.round() as i64);
    }
    if let Some(rest) = meta.strip_suffix('s').filter(|rest| !rest.contains('m')) {
        return rest.parse::<f64>().ok().map(|v| (v * 1000.).round() as i64);
    }
    let (minutes, seconds) = meta.split_once('m')?;
    let seconds = seconds.trim().trim_end_matches('s');
    let minutes: i64 = minutes.trim().parse().ok()?;
    let seconds: f64 = seconds.parse().ok()?;
    Some((minutes as f64 * 60_000. + seconds * 1000.).round() as i64)
}

/// An edit row's `+12 −4`, read back into the two counts.
fn diffstat(meta: &str) -> Option<(usize, usize)> {
    let rest = meta.trim().strip_prefix('+')?;
    let (added, rest) = rest.split_once(' ')?;
    let removed = rest.trim_start_matches('−').trim_start_matches('-');
    Some((added.parse().ok()?, removed.parse().ok()?))
}
