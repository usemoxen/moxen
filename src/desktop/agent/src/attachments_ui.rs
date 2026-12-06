//! Composer and transcript attachment chips:
//! - In the composer, attached images appear both as wrapping thumbnail
//!   previews above the prompt (stamped with `#1`, `#2`, … badges) AND as
//!   native atomic `Mark::Pill` chips inside the prompt text carrying a live
//!   mini-thumbnail, matching the TUI's `[Image #N]` workflow.
//! - Deleting a pill via Backspace detaches its image; clicking `×` on a
//!   thumbnail removes its pill; clicking either opens the full-screen viewer.
//! - Serializing the draft expands each pill to `[Image #N]` on the wire so
//!   both the model and the TUI read identical tokens.
//! - In transcript user bubbles, `[Image #N]` and file/folder markdown chips
//!   render as interactive inline Rune pills with live mini-thumbnails.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ops::Range,
    path::{Path, PathBuf},
};

use moxen_agent_data::{
    attachments::{Asset, Image},
    language,
};
use moxen_ui::{
    Palette, Theme, controls, icons,
    tokens::{radius, type_},
};
use rune::{Color, El, PillStyle, TextEdit, el, icon, row, text};

use crate::{
    image_viewer::{self, ImageSource, ImageViewer, ViewedImage},
    state::State,
};

/// Side length of one composer image thumbnail tile, in points.
const THUMB: f32 = 56.;
/// Pixel cap when decoding a composer thumbnail (2× Retina for 56 pt = 112 px).
const THUMB_EDGE: u32 = 200;
/// Pixel cap when decoding an inline mini-thumbnail inside a pill chip.
const PILL_EDGE: u32 = 64;

type Decoded = Option<rune::Pixels>;

fn decode_cached(path: &Path, edge: u32) -> Decoded {
    thread_local! {
        static CACHE: RefCell<HashMap<(PathBuf, u32), Decoded>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((path.to_path_buf(), edge))
            .or_insert_with(|| {
                let format = Asset::image_format(path)?;
                let bytes = std::fs::read(path).ok()?;
                let (w, h, rgba) = Image::from_bytes(format, bytes).rgba(edge)?;
                Some(rune::Pixels::from_rgba(w, h, rgba))
            })
            .clone()
    })
}

pub fn decode_pill_thumb(path: &Path) -> Option<rune::Pixels> {
    decode_cached(path, PILL_EDGE)
}

/// Builds the pill id stored in `TextEdit` for an attached image.
pub fn pill_id(num: usize, path: &Path) -> String {
    format!("img:{num}:{}", path.to_string_lossy())
}

/// Extracts `(number, path_str)` from an image pill id (`"img:<n>:<path>"`).
pub fn parse_pill_id(id: &str) -> Option<(usize, &str)> {
    let rest = id.strip_prefix("img:")?;
    let (num_str, path) = rest.split_once(':')?;
    let num = num_str.parse::<usize>().ok()?;
    Some((num, path))
}

/// Highest `[Image #N]` number already present in `edit` (either as a pill or
/// plain text), plus one, matching `src/tui/model/imagetokens.ts`.
pub fn next_image_number(edit: &TextEdit, existing: &HashMap<PathBuf, usize>) -> usize {
    let mut highest = existing.values().copied().max().unwrap_or(0);
    for (_, id) in edit.pills() {
        if let Some((n, _)) = parse_pill_id(id) {
            highest = highest.max(n);
        }
    }
    for num in find_image_token_numbers(&edit.text) {
        highest = highest.max(num);
    }
    highest + 1
}

/// Inserts an atomic `Image #N` pill into `edit` at the caret with clean spacing.
pub fn insert_image_pill(edit: &mut TextEdit, num: usize, path: &Path) {
    let (start, _) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
    let needs_leading = start > 0
        && edit.text[..start]
            .chars()
            .next_back()
            .is_some_and(|ch| !ch.is_whitespace());
    if needs_leading {
        edit.insert(" ");
    }
    let id = pill_id(num, path);
    let label = format!("Image #{num}");
    edit.insert_pill(id, &label);
    let after = edit.focus.min(edit.text.len());
    let needs_trailing = edit.text[after..]
        .chars()
        .next()
        .is_none_or(|ch| !ch.is_whitespace());
    if needs_trailing {
        edit.insert(" ");
    }
}

/// Removes the `Image #N` pill associated with `path` from `edit`, closing any
/// adjacent duplicate space it leaves behind.
pub fn remove_image_pill(edit: &mut TextEdit, path: &Path) {
    let target = path.to_string_lossy();
    let range = edit.pills().find_map(|(range, id)| {
        let (_, p) = parse_pill_id(id)?;
        (p == target.as_ref()).then_some(range)
    });
    let Some(range) = range else {
        return;
    };
    let mut start = range.start;
    let mut end = range.end;
    if edit.text.as_bytes().get(end) == Some(&b' ') {
        end += 1;
    } else if start > 0 && edit.text.as_bytes().get(start - 1) == Some(&b' ') {
        start -= 1;
    }
    let prev_focus = edit.focus;
    edit.set_selection(start, end);
    edit.insert("");
    let removed = end - start;
    let next_caret = if prev_focus >= end {
        prev_focus.saturating_sub(removed)
    } else if prev_focus > start {
        start
    } else {
        prev_focus
    }
    .min(edit.text.len());
    edit.set_selection(next_caret, next_caret);
}

/// Keeps `attachments` and `image_pills` synchronized with the live `Image #N`
/// pills in `edits` in both directions:
/// - Deleting a pill (Backspace, Cut, Clear) detaches its paired image file.
/// - Restoring a pill (Cmd+Z / Undo) re-attaches its paired image file when it
///   still exists on disk so the files are never lost behind restored pills.
pub fn sync_attachments_with_pills(
    edits: &[&TextEdit],
    attachments: &mut Vec<PathBuf>,
    image_pills: &mut HashMap<PathBuf, usize>,
) -> bool {
    let mut live_ordered: Vec<(usize, PathBuf)> = Vec::new();
    let mut live: HashSet<String> = HashSet::new();
    for edit in edits {
        for (_, id) in edit.pills() {
            if let Some((num, p)) = parse_pill_id(id)
                && live.insert(p.to_string())
            {
                live_ordered.push((num, PathBuf::from(p)));
            }
        }
    }
    if image_pills.is_empty() && live.is_empty() {
        return false;
    }
    let mut changed = false;
    // Restore any image whose pill returned (e.g. via Undo) while its file is
    // still present on disk.
    for (num, path) in live_ordered {
        if !image_pills.contains_key(&path) && path.exists() {
            image_pills.insert(path.clone(), num);
            if !attachments.contains(&path) {
                attachments.push(path);
            }
            changed = true;
        }
    }
    let before = attachments.len();
    attachments.retain(|path| {
        if !image_pills.contains_key(path) {
            return true;
        }
        live.contains(path.to_string_lossy().as_ref())
    });
    let pills_before = image_pills.len();
    image_pills.retain(|path, _| live.contains(path.to_string_lossy().as_ref()));
    changed || attachments.len() != before || image_pills.len() != pills_before
}

/// Serializes `edit`'s text for the server wire, expanding each inline image
/// pill (`Image #1`) into the canonical TUI token (`[Image #1]`).
pub fn serialize_prompt_text(edit: &TextEdit) -> String {
    let mut pills: Vec<(Range<usize>, usize)> = edit
        .pills()
        .filter_map(|(r, id)| parse_pill_id(id).map(|(n, _)| (r, n)))
        .collect();
    if pills.is_empty() {
        return edit.text.clone();
    }
    pills.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(edit.text.len() + pills.len() * 2);
    let mut cursor = 0usize;
    for (range, num) in pills {
        if range.start < cursor || range.end > edit.text.len() {
            continue;
        }
        out.push_str(&edit.text[cursor..range.start]);
        out.push_str(&format!("[Image #{num}]"));
        cursor = range.end;
    }
    out.push_str(&edit.text[cursor..]);
    out
}

/// Style for inline image pills (shared between composer `text_input` and
/// transcript user bubbles).
pub fn image_pill_style(t: Palette) -> PillStyle {
    PillStyle::new()
        .bg(t.accent.alpha(0.14))
        .fg(t.accent_ink)
        .ring(t.accent.alpha(0.32), 1.0)
        .radius(6.0)
        .pad_x(6.0)
        .margin_x(2.0)
}

/// Style for neutral inline file/folder pills in user bubbles.
pub fn file_pill_style(t: Palette) -> PillStyle {
    PillStyle::new()
        .bg(t.overlay_selected)
        .fg(t.ink_1)
        .ring(t.line_2, 1.0)
        .radius(6.0)
        .pad_x(6.0)
        .margin_x(2.0)
}

/// Decorates a composer `text_input` with styled `Image #N` pill chips,
/// leading live mini-thumbnails, `[Image #N]` clipboard copy text, and
/// click-to-open-fullscreen preview.
pub fn decorate_input(field: El, theme: Theme) -> El {
    let t = theme.palette();
    let style = image_pill_style(t);
    field
        .pill_style(move |_| style)
        .pill_image(|id| {
            let (_, path) = parse_pill_id(id)?;
            decode_pill_thumb(Path::new(path))
        })
        .pill_copy_text(|id| parse_pill_id(id).map(|(n, _)| format!("[Image #{n}]")))
        .on_pill_press(|s: &mut State, id: &str, _, _| {
            let Some((_, target)) = parse_pill_id(id) else {
                return false;
            };
            let images: Vec<(PathBuf, ViewedImage)> = s
                .attachments
                .iter()
                .filter(|path| Asset::image_format(path).is_some())
                .map(|path| {
                    let label = match s.image_pills.get(path) {
                        Some(n) => format!("Image #{n} · {}", image_viewer::display_name(path)),
                        None => image_viewer::display_name(path),
                    };
                    (
                        path.clone(),
                        ViewedImage {
                            label,
                            source: ImageSource::File(path.clone()),
                        },
                    )
                })
                .collect();
            if let Some(idx) = images
                .iter()
                .position(|(p, _)| p.to_string_lossy().as_ref() == target)
            {
                let set = images.into_iter().map(|(_, v)| v).collect();
                s.viewer = ImageViewer::open(set, idx);
                return true;
            }
            false
        })
}

/// Wrapping strip of attachments shown above the composer prompt: image files
/// render as thumbnail tiles stamped with their `#N` tag badge that open the
/// full-screen viewer on click; other files render as compact chips.
pub fn strip(attachments: &[PathBuf], numbers: &HashMap<PathBuf, usize>, theme: Theme) -> El {
    let t = theme.palette();
    let image_set: Vec<ViewedImage> = attachments
        .iter()
        .filter(|path| Asset::image_format(path).is_some())
        .map(|path| {
            let label = match numbers.get(path) {
                Some(n) => format!("Image #{n} · {}", image_viewer::display_name(path)),
                None => image_viewer::display_name(path),
            };
            ViewedImage {
                label,
                source: ImageSource::File(path.clone()),
            }
        })
        .collect();
    let mut items = row()
        .key("attachments")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(8.);
    let mut image_index = 0usize;
    for (at, path) in attachments.iter().enumerate() {
        let is_image = Asset::image_format(path).is_some();
        if is_image && let Some(pixels) = decode_cached(path, THUMB_EDGE) {
            let name = image_viewer::display_name(path);
            let num = numbers.get(path).copied().unwrap_or(image_index + 1);
            let remove_label = crate::words::remove_file(&name);
            let preview_label = format!(
                "{} (Image #{num})",
                language::desktop("Preview image", "Ver imagen")
            );
            let set = image_set.clone();
            let open_at = image_index;
            image_index += 1;
            let badge_label = format!("#{num}");
            let tile = el()
                .key(format!("attachment-{at}"))
                .size(THUMB, THUMB)
                .radius(radius::MD)
                .border(1., t.line_1)
                .clip_rounded(radius::MD)
                .child(
                    controls::button(
                        el().size(THUMB, THUMB),
                        &format!("attachment-{at}-preview"),
                        &preview_label,
                        t,
                    )
                    .radius(radius::MD)
                    .help(preview_label)
                    .on_press(move |s: &mut State| {
                        s.viewer = ImageViewer::open(set.clone(), open_at);
                    })
                    .child(
                        el().size(THUMB, THUMB)
                            .pixels_fit(&pixels, rune::SurfaceFit::Fill),
                    ),
                )
                // Matching `#N` tag badge anchored bottom-left.
                .child(
                    row()
                        .absolute(4., THUMB - 19.)
                        .h(15.)
                        .px(4.)
                        .center()
                        .radius(radius::XS)
                        .fill(Color::BLACK.alpha(0.72))
                        .child(
                            text(badge_label)
                                .font(type_::MICRO)
                                .color(Color::WHITE)
                                .nowrap(),
                        ),
                )
                .child(
                    controls::button(
                        row().size(18., 18.).center(),
                        &format!("attachment-{at}-remove"),
                        &remove_label,
                        t,
                    )
                    .absolute(THUMB - 21., 3.)
                    .radius(radius::FULL)
                    .fill(Color::BLACK.alpha(0.68))
                    .hover_fill(Color::BLACK.alpha(0.85))
                    .help(remove_label)
                    .on_press(move |s: &mut State| s.detach(at))
                    .child(icon(&icons::CLOSE, 10.).color(Color::WHITE)),
                );
            items = items.child(tile);
        } else {
            if is_image {
                image_index += 1;
            }
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            items = items.child(controls::attachment_chip(
                &format!("attachment-{at}"),
                &name,
                &crate::words::remove_file(&name),
                t,
                move |s: &mut State| s.detach(at),
            ));
        }
    }
    items
}

/// One parsed inline chip inside a user message bubble.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserChipKind {
    /// `[Image #N]`, `[Image N]`, or `⟦Image#N⟧` (1-based number).
    Image(usize),
    /// `[📄 name](path)` or `[📁 name](path)`.
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserChip {
    pub range: Range<usize>,
    pub kind: UserChipKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUserText {
    pub display: String,
    pub chips: Vec<UserChip>,
    /// True when the message had any non-whitespace prose outside image tags.
    pub has_prose: bool,
}

/// Parses a user message into clean display text plus byte ranges for inline
/// `Image #N` and file/folder pills (matching `src/tui/model/messagechips.ts`).
pub fn parse_user_chips(body: &str) -> ParsedUserText {
    let mut display = String::with_capacity(body.len());
    let mut chips = Vec::new();
    let mut has_prose = false;
    let mut i = 0usize;
    let bytes = body.as_bytes();
    while i < body.len() {
        let rest = &body[i..];
        if let Some((consumed, num)) = match_image_token(rest) {
            let start = display.len();
            let label = format!("Image #{num}");
            display.push_str(&label);
            let end = display.len();
            chips.push(UserChip {
                range: start..end,
                kind: UserChipKind::Image(num),
            });
            i += consumed;
            continue;
        }
        if let Some((consumed, label)) = match_file_chip(rest) {
            has_prose = true;
            let start = display.len();
            display.push_str(label);
            let end = display.len();
            chips.push(UserChip {
                range: start..end,
                kind: UserChipKind::File,
            });
            i += consumed;
            continue;
        }
        let ch = rest.chars().next().unwrap();
        if !ch.is_whitespace() {
            has_prose = true;
        }
        display.push(ch);
        i += ch.len_utf8();
        let _ = bytes;
    }
    ParsedUserText {
        display: display.trim().to_string(),
        chips: {
            let leading = display.len() - display.trim_start().len();
            let trimmed_len = display.trim().len();
            chips
                .into_iter()
                .filter_map(|mut c| {
                    if c.range.start >= leading && c.range.end <= leading + trimmed_len {
                        c.range.start -= leading;
                        c.range.end -= leading;
                        Some(c)
                    } else {
                        None
                    }
                })
                .collect()
        },
        has_prose,
    }
}

fn find_image_token_numbers(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if let Some((consumed, num)) = match_image_token(&text[i..]) {
            out.push(num);
            i += consumed;
        } else {
            let ch = text[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }
    out
}

/// Matches `[Image #1]`, `[Image 1]`, or `⟦Image#1⟧` at the start of `s`.
fn match_image_token(s: &str) -> Option<(usize, usize)> {
    if let Some(after) = s.strip_prefix("[Image ") {
        let after_hash = after.strip_prefix('#').unwrap_or(after);
        let digits = after_hash
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after_hash.len());
        if digits > 0 && after_hash[digits..].starts_with(']') {
            let num = after_hash[..digits].parse::<usize>().ok()?;
            let consumed = s.len() - after_hash[digits + 1..].len();
            return Some((consumed, num));
        }
    }
    if let Some(after) = s.strip_prefix("⟦Image#") {
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        if digits > 0 && after[digits..].starts_with('⟧') {
            let num = after[..digits].parse::<usize>().ok()?;
            let consumed = s.len() - after[digits + '⟧'.len_utf8()..].len();
            return Some((consumed, num));
        }
    }
    None
}

/// Matches `[📄 name](<path>)`, `[📄 name](path)`, `[📁 name](<path>)`, `[📁 name](path)`.
fn match_file_chip(s: &str) -> Option<(usize, &str)> {
    let inner = s.strip_prefix('[')?;
    if !(inner.starts_with("📄 ") || inner.starts_with("📁 ")) {
        return None;
    }
    let close_bracket = inner.find(']')?;
    let label = &inner[..close_bracket];
    if label.contains('\n') {
        return None;
    }
    let after_bracket = &inner[close_bracket + 1..];
    let in_paren = after_bracket.strip_prefix('(')?;
    let close_paren = if let Some(angled) = in_paren.strip_prefix('<') {
        let end_angle = angled.find('>')?;
        if !angled[end_angle + 1..].starts_with(')') {
            return None;
        }
        1 + end_angle + 1
    } else {
        let end = in_paren.find([')', '\n'])?;
        if !in_paren[end..].starts_with(')') {
            return None;
        }
        end
    };
    let consumed = 1 + close_bracket + 1 + 1 + close_paren + 1;
    Some((consumed, label))
}
