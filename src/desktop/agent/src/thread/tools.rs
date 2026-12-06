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

/// The most lines an output keeps; its box scrolls through them.
const WHOLE: usize = 2000;
/// The tallest an output box grows before it scrolls inside itself.
const OUTPUT_MAX_H: f32 = 280.;
/// The tallest a diff box grows before it scrolls inside itself.
const DIFF_MAX_H: f32 = 360.;
/// The tallest a command grows above its output before it scrolls.
const COMMAND_MAX_H: f32 = 160.;
/// The spring a disclosure row (tool group, diff) glides on inside the
/// transcript's growth stack, instead of streaming-text pacing.
const FOLD_SPRING: rune::Spring = rune::Spring::new(0.22, 0.0);

/// A command's text coloured as shell, as a code fence would colour it;
/// any other step's text as it is.
fn shell_spans(theme: Theme, kind: Kind, code: &str, el: El) -> El {
    shell_spans_at(theme, kind, code, 0, el)
}

/// [`shell_spans`] for code that starts `at` bytes into the element's text
/// (after a `$ ` prompt).
fn shell_spans_at(theme: Theme, kind: Kind, code: &str, at: usize, el: El) -> El {
    if kind != Kind::Command || code.is_empty() {
        return el;
    }
    let found = rune_kit::syntax::highlight(Some("shell"), code);
    let spans =
        rune_kit::syntax::SyntaxTheme::from_kit(&moxen_ui::kit::kit(theme)).spans(&found, at);
    el.spans(spans)
}

/// A run of tool calls: a summary row, and its steps once opened.
pub fn group(s: &State, theme: Theme, key: &str, steps: &[Step], column: f32) -> El {
    let open = s.thread.group_open(key);
    let running = steps.iter().any(|step| step.running);
    let failed = steps.iter().any(|step| step.failed);
    let head = head(theme, key, steps, open, running, failed);
    let mut block = col()
        .key(key)
        .w_full()
        .py(6.)
        .gap(2.)
        .fold_glide(FOLD_SPRING)
        .child(head);
    let image_set: Vec<crate::image_viewer::ViewedImage> = steps
        .iter()
        .filter_map(|step| step.image_path())
        .map(|path| crate::image_viewer::ViewedImage {
            label: crate::image_viewer::display_name(std::path::Path::new(path)),
            source: crate::image_viewer::ImageSource::Server(
                moxen_agent_data::attachments::Picture::Reply {
                    thread: s.thread.source_id,
                    path: path.to_string(),
                },
            ),
        })
        .collect();
    if let [step] = steps
        && let Some(path) = step.image_path()
    {
        block = block.child(picture(s, theme, path, &image_set, 0));
    }
    if open {
        match steps {
            // A group of one call has no list of its own: its head is its row,
            // so opening it shows the output under that row.
            [step] => {
                if step.has_detail() {
                    block = block.child(detail(theme, step, column));
                }
            }
            _ => {
                let mut list = col().w_full().gap(1.).pb(4.);
                let mut img_idx = 0usize;
                for step in steps {
                    let at = if step.image_path().is_some() {
                        let i = img_idx;
                        img_idx += 1;
                        Some(i)
                    } else {
                        None
                    };
                    list = list.child(step_row(s, theme, step, column, &image_set, at));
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
        let (verb, target) = step.verb_and_target();
        line = line
            .child(glyph(theme, step.kind, step.running, step.failed, 15.))
            .child(text(verb).font(type_::UI).color(t.ink_2))
            .child(shell_spans(
                theme,
                step.kind,
                target,
                text(target)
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
            ));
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
        .on_press_tx({
            let key = key.to_string();
            move |s: &mut State, tx: &mut rune::Tx| {
                s.thread.toggle_group(&key);
                tx.keep_on_screen(&key);
            }
        })
}

/// One call inside an open group: its row, and its detail if it is open.
fn step_row(
    s: &State,
    theme: Theme,
    step: &Step,
    column: f32,
    image_set: &[crate::image_viewer::ViewedImage],
    image_index: Option<usize>,
) -> El {
    let t = theme.palette();
    let open = s.thread.is_open(&step.key);
    let has_detail = step.has_detail();
    let (verb_text, target) = step.verb_and_target();
    // The harness's verbs share one column; a tool's own name is as wide as
    // it is.
    let failed_edit = step.failed && matches!(step.kind, Kind::Edit | Kind::Created);
    let verb = if step.kind == Kind::Tool {
        row()
    } else {
        row().min_w(64.)
    }
    .child(text(verb_text).font(type_::UI).color(if failed_edit {
        t.state_fail_ink
    } else {
        t.ink_2
    }));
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
        .child(shell_spans(
            theme,
            step.kind,
            target,
            text(target)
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
        ))
        .child(el().grow(1.));
    if !step.failed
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
    } else if !step.meta.is_empty() && (!step.failed || diffstat(&step.meta).is_none()) {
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
            .on_press_tx({
                let key = step.key.clone();
                move |s: &mut State, tx: &mut rune::Tx| {
                    s.thread.toggle(&key);
                    tx.keep_on_screen(&key);
                }
            }),
    );
    if open && has_detail {
        block = block.child(detail(theme, step, column));
    }
    if let Some(path) = step.image_path() {
        block = block.child(picture(s, theme, path, image_set, image_index.unwrap_or(0)));
    }
    block
}

/// The tallest a picture a read opened is drawn in the transcript.
const PICTURE_MAX_H: f32 = 240.;

/// A picture the agent read, shown under its row: the server sends it once
/// it is asked for (`crate::poll` asks), and until then the row says so.
fn picture(
    s: &State,
    theme: Theme,
    path: &str,
    image_set: &[crate::image_viewer::ViewedImage],
    index: usize,
) -> El {
    use moxen_agent_data::attachments::Picture;
    let t = theme.palette();
    let source = Picture::Reply {
        thread: s.thread.source_id,
        path: path.to_string(),
    };
    let wrap = |inner: El| row().w_full().pl(28.).pr(2.).pb(6.).child(inner);
    match s.source.server().image(&source) {
        Some(Ok(image)) => match pixels(&image) {
            Some((pixels, w, h)) => {
                let height = (h as f32).min(PICTURE_MAX_H);
                let width = height * w as f32 / h.max(1) as f32;
                let set = image_set.to_vec();
                let label = crate::image_viewer::display_name(std::path::Path::new(path));
                wrap(
                    controls::button(
                        el().w(width)
                            .h(height)
                            .radius(radius::MD)
                            .border(1., t.line_1)
                            .clip_rounded(radius::MD),
                        &format!("picture-{path}"),
                        &label,
                        t,
                    )
                    .radius(radius::MD)
                    .on_press(move |s: &mut State| {
                        s.viewer = crate::image_viewer::ImageViewer::open(set.clone(), index);
                    })
                    .child(
                        el().w(width)
                            .h(height)
                            .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                    ),
                )
            }
            None => wrap(
                text(words::picture_unreadable())
                    .font(type_::SMALL)
                    .color(t.ink_3),
            ),
        },
        Some(Err(why)) => wrap(text(why).font(type_::SMALL).color(t.ink_3)),
        None => wrap(
            text(words::picture_loading())
                .font(type_::SMALL)
                .color(t.ink_3),
        ),
    }
}

/// Decoded pixels and their size.
type Decoded = Option<(rune::Pixels, u32, u32)>;

/// An image's pixels, decoded once per image and kept while it is drawn.
fn pixels(image: &std::sync::Arc<moxen_agent_data::attachments::Image>) -> Decoded {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static DECODED: RefCell<HashMap<u64, Decoded>> = RefCell::new(HashMap::new());
    }
    DECODED.with(|cache| {
        cache
            .borrow_mut()
            .entry(image.id)
            .or_insert_with(|| {
                image
                    .rgba(1600)
                    .map(|(w, h, rgba)| (rune::Pixels::from_rgba(w, h, rgba), w, h))
            })
            .clone()
    })
}

/// What a step produced: a diff, a thought, or plain output.
fn detail(theme: Theme, step: &Step, column: f32) -> El {
    let t = theme.palette();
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
    // Blank lines at either end are padding the box already has.
    let lines: Vec<&str> = body.trim_matches('\n').lines().collect();
    let shown = lines.len().min(WHOLE);
    let mut body = col().w_full().gap(0.);
    if let Some(diff) = step.diff() {
        let target = step.verb_and_target().1;
        let lang = rune_kit::syntax::lang_for_path(target);
        let syntax_theme = rune_kit::syntax::SyntaxTheme::from_kit(&moxen_ui::kit::kit(theme));
        let max_digits = diff.iter().map(|l| l.number.len()).max().unwrap_or(0);
        let gutter = if max_digits == 0 {
            0.
        } else {
            (max_digits as f32 * 7.8 + 8.).max(28.)
        };
        let min_w = (column - 32.).max(200.);
        let mut list = col().min_w(min_w).py(4.);
        for line in diff {
            list = list.child(diff_line(theme, &line, lang, &syntax_theme, gutter));
        }
        body = body.child(
            col()
                .key(format!("diff-{}", step.key))
                .w_full()
                .max_h(DIFF_MAX_H)
                .radius(radius::MD)
                .fill(t.surface_sunk)
                .border(1., t.line_1)
                .clip_rounded(radius::MD)
                .scroll_xy()
                .child(list),
        );
    } else if step.kind == Kind::Thought {
        // A thought wraps in the column, with a rail at its left.
        body = body.child(
            col()
                .w_full()
                .pl(12.)
                .border_sides([0., 0., 0., 2.], t.line_2)
                .child(
                    text(lines[..shown].join("\n"))
                        .font(type_::UI.italic())
                        .color(t.ink_2)
                        .w_full()
                        .wrap()
                        .selectable(true),
                ),
        );
    } else {
        // A command reads whole above what it printed, coloured as shell:
        // the row shows only its first line. It scrolls on its own, as the
        // output under it does.
        let failed_edit = step.failed && matches!(step.kind, Kind::Edit | Kind::Created);
        let mut card = col()
            .w_full()
            .radius(radius::MD)
            .fill(if failed_edit {
                t.state_fail_soft
            } else {
                t.surface_sunk
            })
            .border(
                1.,
                if failed_edit {
                    t.state_fail.alpha(0.35)
                } else {
                    t.line_1
                },
            )
            .clip_rounded(radius::MD);
        if !step.asked.is_empty() {
            // The prompt is two bytes, `$ `; the colours start after it.
            let command = format!("$ {}", step.asked);
            card = card.child(
                col()
                    .key(format!("command-{}", step.key))
                    .w_full()
                    .max_h(COMMAND_MAX_H)
                    .scroll(rune::ScrollSpec::default())
                    .border_sides([0., 0., if shown > 0 { 1. } else { 0. }, 0.], t.line_1)
                    .child(shell_spans_at(
                        theme,
                        Kind::Command,
                        &step.asked,
                        2,
                        text(command.clone())
                            .font(type_::CODE_UI)
                            .color(t.ink_1)
                            .w_full()
                            .wrap_anywhere()
                            .padding(10.)
                            .selectable(true),
                    )),
            );
        }
        // The whole output in a box of fixed height that scrolls on its
        // own, as a desktop reads it: no "Show all", nothing cut short.
        if shown > 0 {
            card = card.child(
                col()
                    .key(format!("output-{}", step.key))
                    .w_full()
                    .max_h(OUTPUT_MAX_H)
                    .scroll(rune::ScrollSpec::default())
                    .child(
                        text(lines[..shown].join("\n"))
                            .font(type_::CODE_UI)
                            .color(if failed_edit {
                                t.state_fail_ink
                            } else {
                                t.ink_2
                            })
                            .w_full()
                            .wrap_anywhere()
                            .padding(10.)
                            .selectable(true),
                    ),
            );
        }
        body = body.child(card);
    }
    let _ = column;
    // Indented to the step's verb, with no divider: the row above is its
    // heading.
    row().w_full().pl(28.).pr(2.).pb(4.).child(body.w_full())
}
/// One line of a diff: its gutter number (when hunk numbers are known), its
/// sign, and syntax-highlighted code with indentation preserved.
fn diff_line(
    theme: Theme,
    line: &DiffLine,
    lang: Option<&str>,
    syntax: &rune_kit::syntax::SyntaxTheme,
    gutter: f32,
) -> El {
    let t = theme.palette();
    if line.hunk {
        return row().w_full().px(10.).py(3.).child(
            text(&line.text)
                .font(type_::CODE_UI)
                .color(t.ink_3)
                .nowrap(),
        );
    }
    let fill = if line.added {
        t.diff_add_soft
    } else if line.removed {
        t.diff_del_soft
    } else {
        Color::TRANSPARENT
    };
    let expanded = line.text.replace('\t', "    ");
    let mut code = text(&expanded)
        .font(type_::CODE_UI)
        .color(if line.added || line.removed {
            t.ink_1
        } else {
            t.ink_2
        })
        .nowrap()
        .selectable(true);
    if !expanded.is_empty()
        && let Some(lang) = lang
    {
        let found = rune_kit::syntax::highlight(Some(lang), &expanded);
        let spans = syntax.spans(&found, 0);
        if !spans.is_empty() {
            code = code.spans(spans);
        }
    }
    row()
        .w_full()
        .px(10.)
        .items_center()
        .gap(6.)
        .fill(fill)
        .children((gutter > 0.).then(|| {
            text(&line.number)
                .font(type_::CODE_UI.features("'tnum' 1"))
                .color(t.ink_3)
                .w(gutter)
                .min_w(gutter)
                .align(rune::Align::End)
        }))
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
                .w(10.)
                .min_w(10.),
        )
        .child(code)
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

#[cfg(test)]
mod tests {
    use moxen_agent_data::attachments::{Image, ImageFormat};
    use moxen_ui::Theme;
    use rune::{Env, Runtime, text::TextSystem};

    /// A 4×2 PNG, red.
    fn png() -> Image {
        let mut bytes = std::io::Cursor::new(vec![]);
        image_png(&mut bytes);
        Image::from_bytes(ImageFormat::Png, bytes.into_inner())
    }

    fn image_png(out: &mut std::io::Cursor<Vec<u8>>) {
        // The smallest valid PNG the data crate's decoder takes, written by
        // hand would be noise; the data crate encodes one for us.
        let rgba = [255u8, 0, 0, 255].repeat(8);
        moxen_agent_data::attachments::encode_png_for_tests(4, 2, &rgba, out);
    }

    /// A picture the agent read is drawn under its row, at its own
    /// proportions, once the server has sent it; the row read "0 lines".
    #[test]
    fn a_read_picture_is_drawn_under_its_row() {
        let state = crate::State::over(Box::new(crate::fixtures::Fixtures::with_picture(
            0,
            "/tmp/shot.png",
            png(),
        )));
        fn view(s: &crate::State, _: &mut rune::Cx<crate::State>) -> rune::El {
            super::picture(s, Theme::Dark, "/tmp/shot.png", &[], 0)
        }
        let mut rt = Runtime::new(state, view, (600., 400.), Env::new(true, 2.));
        rt.text = TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
        rt.frame(0.);
        let (rect, ..) = rt.presented("picture-/tmp/shot.png").expect("the picture");
        assert!(
            rect[3] > 0. && (rect[2] / rect[3] - 2.).abs() < 0.01,
            "2:1 as drawn: {rect:?}"
        );
    }
}
