//! Composer and transcript attachment chips:
//! - In the composer, attached images appear both as wrapping thumbnail
//!   previews above the prompt (stamped with `#1`, `#2`, … badges) AND as
//!   native atomic `Mark::Pill` chips inside the prompt text carrying a live
//!   mini-thumbnail, matching the TUI's `[Image #N]` workflow.
//! - Every other file or folder is an inline pill only, named by its file
//!   name, where the person put it in the prompt; nothing rides above it.
//! - Deleting a pill via Backspace detaches its file; clicking `×` on a
//!   thumbnail removes its pill; clicking an image opens the full-screen viewer.
//! - Serializing the draft expands each image pill to `[Image #N]` and each
//!   file pill to the TUI's `[📄 name](<path>)` chip, so both the model and
//!   the TUI read identical tokens.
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

/// Builds the pill id stored in `TextEdit` for an attached file or folder.
pub fn file_pill_id(path: &Path) -> String {
    format!("file:{}", path.to_string_lossy())
}

/// The path a file pill id (`"file:<path>"`) names.
pub fn parse_file_pill_id(id: &str) -> Option<&str> {
    id.strip_prefix("file:")
}

/// The path any pill id names, image or file.
fn pill_path(id: &str) -> Option<&str> {
    parse_pill_id(id)
        .map(|(_, path)| path)
        .or_else(|| parse_file_pill_id(id))
}

/// Highest `#N` number currently assigned to an attached image pill in `edit`
/// or `existing`, plus one. Plain-text `[Image #N]` strings in the prompt are
/// ignored so pasting or editing text that mentions `[Image #1..3]` never
/// shifts real attachments to `#4`, `#5`, `#6`.
pub fn next_image_number(edit: &TextEdit, existing: &HashMap<PathBuf, usize>) -> usize {
    let mut highest = existing.values().copied().max().unwrap_or(0);
    for (_, id) in edit.pills() {
        if let Some((n, _)) = parse_pill_id(id) {
            highest = highest.max(n);
        }
    }
    highest + 1
}

/// Exact composer selection captured on Cmd+C / Cmd+X when it contains at
/// least one image or file pill, so pasting into another composer preserves
/// exact whitespace/newlines and re-attaches every pill with clean numbering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopiedDraft {
    pub plain: String,
    pub html: String,
    pub text: String,
    pub pills: Vec<(Range<usize>, String)>,
}

/// Builds a rich clipboard payload plus lossless [`CopiedDraft`] for `edit`'s
/// current selection whenever it wholly contains at least one pill. Returns
/// `None` for plain selections so Rune's default copy runs unchanged.
pub fn copy_selection_with_pills(edit: &TextEdit) -> Option<(rune::ClipboardContent, CopiedDraft)> {
    let (a, b) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
    if a == b || b > edit.text.len() {
        return None;
    }
    let pills: Vec<(Range<usize>, String)> = edit
        .pills()
        .filter(|(r, _)| r.start >= a && r.end <= b)
        .map(|(r, id)| ((r.start - a)..(r.end - a), id.to_string()))
        .collect();
    if pills.is_empty() {
        return None;
    }
    let plain = edit.selected_with_pills(|id| {
        parse_pill_id(id)
            .map(|(n, _)| format!("[Image #{n}]"))
            .or_else(|| parse_file_pill_id(id).map(str::to_string))
    });
    let html = edit.selected_html();
    let content = rune::ClipboardContent::new(plain.clone()).with_html(html.clone());
    let copied = CopiedDraft {
        plain,
        html,
        text: edit.text[a..b].to_string(),
        pills,
    };
    Some((content, copied))
}

/// Pastes a composer fragment carrying pills into `edit`, re-attaching every
/// surviving image or file and renumbering pasted image pills cleanly for the
/// destination composer.
pub fn paste_with_pills(
    edit: &mut TextEdit,
    attachments: &mut Vec<PathBuf>,
    image_pills: &mut HashMap<PathBuf, usize>,
    text: &str,
    pills: &[(Range<usize>, String)],
) {
    // Clear any active selection first so replaced pills release their numbers.
    if edit.anchor != edit.focus {
        edit.insert("");
    }
    sync_attachments_with_pills(&[edit], attachments, image_pills);

    let mut ordered: Vec<(Range<usize>, &str)> = pills
        .iter()
        .map(|(r, id)| (r.clone(), id.as_str()))
        .collect();
    ordered.sort_by_key(|(r, _)| r.start);

    let mut cursor = 0usize;
    for (range, id) in ordered {
        if range.start < cursor || range.end > text.len() {
            continue;
        }
        if range.start > cursor {
            edit.insert(&text[cursor..range.start]);
        }
        if let Some((_, path_str)) = parse_pill_id(id) {
            let path = PathBuf::from(path_str);
            if path.exists() {
                let num = if let Some(&existing) = image_pills.get(&path) {
                    existing
                } else {
                    let n = next_image_number(edit, image_pills);
                    image_pills.insert(path.clone(), n);
                    n
                };
                if !attachments.contains(&path) {
                    attachments.push(path.clone());
                }
                edit.insert_pill(pill_id(num, &path), &format!("Image #{num}"));
            }
        } else if let Some(path_str) = parse_file_pill_id(id) {
            let path = PathBuf::from(path_str);
            if path.exists() {
                if !attachments.contains(&path) {
                    attachments.push(path.clone());
                }
                edit.insert_pill(file_pill_id(&path), &image_viewer::display_name(&path));
            } else {
                edit.insert(path_str);
            }
        } else {
            edit.insert(&text[range.clone()]);
        }
        cursor = range.end;
    }
    if cursor < text.len() {
        edit.insert(&text[cursor..]);
    }
}

/// Inserts an atomic `Image #N` pill into `edit` at the caret with clean spacing.
pub fn insert_image_pill(edit: &mut TextEdit, num: usize, path: &Path) {
    insert_pill(edit, pill_id(num, path), &format!("Image #{num}"));
}

/// Inserts an atomic file pill, named by the file's name, at the caret.
pub fn insert_file_pill(edit: &mut TextEdit, path: &Path) {
    insert_pill(edit, file_pill_id(path), &image_viewer::display_name(path));
}

fn insert_pill(edit: &mut TextEdit, id: String, label: &str) {
    let (start, _) = (edit.anchor.min(edit.focus), edit.anchor.max(edit.focus));
    let needs_leading = start > 0
        && edit.text[..start]
            .chars()
            .next_back()
            .is_some_and(|ch| !ch.is_whitespace());
    if needs_leading {
        edit.insert(" ");
    }
    edit.insert_pill(id, label);
    let after = edit.focus.min(edit.text.len());
    let needs_trailing = edit.text[after..]
        .chars()
        .next()
        .is_none_or(|ch| !ch.is_whitespace());
    if needs_trailing {
        edit.insert(" ");
    }
}

/// Removes the pill (image or file) associated with `path` from `edit`,
/// closing any adjacent duplicate space it leaves behind.
pub fn remove_pill(edit: &mut TextEdit, path: &Path) {
    let target = path.to_string_lossy();
    let range = edit.pills().find_map(|(range, id)| {
        let p = pill_path(id)?;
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

/// Keeps `attachments` and `image_pills` synchronized with the live pills in
/// `edits` in both directions:
/// - Deleting a pill (Backspace, Cut, Clear) detaches its paired file.
/// - Restoring a pill (Cmd+Z / Undo) re-attaches its paired file when it
///   still exists on disk so the files are never lost behind restored pills.
///
/// Every attachment that is not an image is carried by a file pill, so one
/// whose pill is gone has been deleted from the prompt.
pub fn sync_attachments_with_pills(
    edits: &[&TextEdit],
    attachments: &mut Vec<PathBuf>,
    image_pills: &mut HashMap<PathBuf, usize>,
) -> bool {
    let mut live_ordered: Vec<(usize, PathBuf)> = Vec::new();
    let mut live: HashSet<String> = HashSet::new();
    let mut live_files: Vec<PathBuf> = Vec::new();
    for edit in edits {
        for (_, id) in edit.pills() {
            if let Some((num, p)) = parse_pill_id(id)
                && live.insert(p.to_string())
            {
                live_ordered.push((num, PathBuf::from(p)));
            } else if let Some(p) = parse_file_pill_id(id)
                && live.insert(p.to_string())
            {
                live_files.push(PathBuf::from(p));
            }
        }
    }
    let mut changed = false;
    for path in live_files {
        if !attachments.contains(&path) && path.exists() {
            attachments.push(path);
            changed = true;
        }
    }
    let before = attachments.len();
    attachments.retain(|path| {
        Asset::image_format(path).is_some() || live.contains(path.to_string_lossy().as_ref())
    });
    changed |= attachments.len() != before;
    if image_pills.is_empty() && live_ordered.is_empty() {
        return changed;
    }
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
/// pill (`Image #1`) into the canonical TUI token (`[Image #1]`) and each file,
/// video, or recording pill into its `[📄 name](<path>)` chip (matching the
/// TUI's `pathattachments.ts` so inline placement stays intact in both clients).
pub fn serialize_prompt_text(edit: &TextEdit) -> String {
    let mut pills: Vec<(Range<usize>, String)> = edit
        .pills()
        .filter_map(|(r, id)| {
            if let Some((n, _)) = parse_pill_id(id) {
                return Some((r, format!("[Image #{n}]")));
            }
            let path = Path::new(parse_file_pill_id(id)?);
            let token = match Asset::local(path.to_path_buf(), false) {
                Ok(Asset::Path { directory, .. }) => {
                    moxen_agent_data::attachments::path_chip(path, directory)
                }
                Ok(Asset::Video { .. } | Asset::Audio { .. }) => {
                    moxen_agent_data::attachments::path_chip(path, false)
                }
                Ok(Asset::Image { .. }) => String::new(),
                // Unreadable now: the send reports it from the attachment.
                Err(_) => moxen_agent_data::attachments::path_chip(path, path.is_dir()),
            };
            Some((r, token))
        })
        .collect();
    if pills.is_empty() {
        return edit.text.clone();
    }
    pills.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(edit.text.len() + pills.len() * 2);
    let mut cursor = 0usize;
    for (range, token) in pills {
        if range.start < cursor || range.end > edit.text.len() {
            continue;
        }
        out.push_str(&edit.text[cursor..range.start]);
        out.push_str(&token);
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

/// Opens an attached local file (e.g. a video or recording) in the OS default
/// viewer without blocking the UI thread.
pub fn open_local_file(path: &Path) {
    if !path.exists() {
        return;
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .spawn();
}

/// Decorates a composer `text_input` with styled `Image #N` pill chips,
/// leading live mini-thumbnails, `[Image #N]` clipboard copy text, and
/// click-to-open-fullscreen preview.
pub fn decorate_input(field: El, theme: Theme) -> El {
    let t = theme.palette();
    let image = image_pill_style(t);
    let file = file_pill_style(t);
    field
        .pill_style(move |id| {
            if parse_file_pill_id(id).is_some() {
                file
            } else {
                image
            }
        })
        .pill_image(|id| {
            let (_, path) = parse_pill_id(id)?;
            decode_pill_thumb(Path::new(path))
        })
        // A file pill leads with what it is, as an image pill leads with
        // its thumbnail.
        .pill_icon(|id| {
            let path = Path::new(parse_file_pill_id(id)?);
            Some(if path.is_dir() {
                &icons::FOLDER
            } else if Asset::is_video_path(path) {
                &crate::glyphs::VIDEO
            } else if Asset::is_audio_path(path) {
                &crate::glyphs::AUDIO
            } else {
                &crate::glyphs::FILE
            })
        })
        .pill_copy_text(|id| {
            parse_pill_id(id)
                .map(|(n, _)| format!("[Image #{n}]"))
                .or_else(|| parse_file_pill_id(id).map(str::to_string))
        })
        .on_input_copy(|s: &mut State, _, _| s.copy_from_draft())
        .on_pill_press(|s: &mut State, id: &str, _, _| {
            if let Some(target) = parse_file_pill_id(id) {
                let path = Path::new(target);
                if Asset::is_video_path(path) || Asset::is_audio_path(path) {
                    open_local_file(path);
                    return true;
                }
                return false;
            }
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

/// Wrapping strip of image thumbnails shown above the composer prompt, each
/// stamped with its `#N` tag badge and opening the full-screen viewer on
/// click; `None` when no attached image can be shown. Other files live only as pills
/// in the prompt.
pub fn strip(
    attachments: &[PathBuf],
    numbers: &HashMap<PathBuf, usize>,
    theme: Theme,
) -> Option<El> {
    if !attachments.iter().any(|path| {
        Asset::image_format(path).is_some_and(|_| decode_cached(path, THUMB_EDGE).is_some())
    }) {
        return None;
    }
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
        } else if is_image {
            // An image that will not decode keeps its inline pill only.
            image_index += 1;
        }
    }
    Some(items)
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
            let clean = label
                .strip_prefix("📄 ")
                .or_else(|| label.strip_prefix("📁 "))
                .unwrap_or(label);
            let start = display.len();
            display.push_str(clean);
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
    match_file_chip_path(s).map(|(consumed, label, _)| (consumed, label))
}

/// [`match_file_chip`], with the path the chip names, as written (still
/// percent-encoded where the wire encoded it).
fn match_file_chip_path(s: &str) -> Option<(usize, &str, &str)> {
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
    let (close_paren, path) = if let Some(angled) = in_paren.strip_prefix('<') {
        let end_angle = angled.find('>')?;
        if !angled[end_angle + 1..].starts_with(')') {
            return None;
        }
        (1 + end_angle + 1, &angled[..end_angle])
    } else {
        let end = in_paren.find([')', '\n'])?;
        if !in_paren[end..].starts_with(')') {
            return None;
        }
        (end, &in_paren[..end])
    };
    let consumed = 1 + close_bracket + 1 + 1 + close_paren + 1;
    Some((consumed, label, path))
}

/// Inserts `text` into `edit` at the caret, turning each `[📄 name](<path>)`
/// chip whose file still exists back into a file pill and attaching it, so a
/// queued message taken back for editing reads as it was written.
pub fn insert_text_with_file_chips(
    edit: &mut TextEdit,
    text: &str,
    attachments: &mut Vec<PathBuf>,
) {
    let mut cursor = 0usize;
    let mut at = 0usize;
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with('[')
            && let Some((consumed, _, written)) = match_file_chip_path(rest)
        {
            let path = PathBuf::from(
                written
                    .replace("%3E", ">")
                    .replace("%3C", "<")
                    .replace("%0D", "\r")
                    .replace("%0A", "\n"),
            );
            if path.exists() {
                if cursor < at {
                    edit.insert(&text[cursor..at]);
                }
                insert_file_pill(edit, &path);
                if !attachments.contains(&path) {
                    attachments.push(path);
                }
                at += consumed;
                // `insert_file_pill` already put a space after the pill.
                if text[at..].starts_with(' ') {
                    at += 1;
                }
                cursor = at;
                continue;
            }
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    if cursor < text.len() {
        edit.insert(&text[cursor..]);
    }
}
