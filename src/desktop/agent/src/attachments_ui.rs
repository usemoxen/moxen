//! Composer attachments: image files render as wrapping thumbnail previews
//! above the prompt (clicking opens a full-size preview), while non-image
//! files stay compact chips beside them.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
};

use moxen_agent_data::{
    attachments::{Asset, Image},
    language,
};
use moxen_ui::{
    Theme, controls, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{Color, El, col, el, icon, row, text};

use crate::state::State;

/// Side length of one composer image thumbnail tile, in points.
const THUMB: f32 = 56.;
/// Pixel cap when decoding a thumbnail (2× Retina for 56 pt = 112 px; 200 px
/// stays sharp with headroom).
const THUMB_EDGE: u32 = 200;
/// Pixel cap when decoding the full-size lightbox preview.
const FULL_EDGE: u32 = 1600;

type Decoded = Option<(rune::Pixels, u32, u32)>;

fn decode_cached(path: &Path, edge: u32) -> Decoded {
    thread_local! {
        static CACHE: RefCell<HashMap<(PathBuf, u32), Decoded>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        let key = (path.to_path_buf(), edge);
        cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| decode_file(path, edge))
            .clone()
    })
}

fn decode_file(path: &Path, edge: u32) -> Decoded {
    let format = Asset::image_format(path)?;
    let bytes = std::fs::read(path).ok()?;
    let (w, h, rgba, orig_w, orig_h) = Image::from_bytes(format, bytes).rgba_with_size(edge)?;
    let pixels = rune::Pixels::from_rgba(w, h, rgba);
    Some((pixels, orig_w, orig_h))
}

fn display_name(path: &Path) -> String {
    let raw = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    if raw.starts_with("pasted-") {
        language::desktop("Pasted image", "Imagen pegada").to_string()
    } else {
        raw.into_owned()
    }
}

/// Wrapping strip of attachments shown above the composer prompt: image files
/// render as thumbnail tiles that open a preview on click; other files render
/// as chips.
pub fn strip(attachments: &[PathBuf], theme: Theme) -> El {
    let t = theme.palette();
    let mut items = row()
        .key("attachments")
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(8.);
    for (at, path) in attachments.iter().enumerate() {
        let is_image = Asset::image_format(path).is_some();
        if is_image && let Some((pixels, _, _)) = decode_cached(path, THUMB_EDGE) {
            let name = display_name(path);
            let remove_label = crate::words::remove_file(&name);
            let preview_path = path.clone();
            let preview_label = format!(
                "{} ({name})",
                language::desktop("Preview image", "Ver imagen")
            );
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
                        s.preview_image = Some(preview_path.clone());
                    })
                    .child(
                        el().size(THUMB, THUMB)
                            .pixels_fit(&pixels, rune::SurfaceFit::Fill),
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

/// Steps through attached images with Left/Right while the preview modal is
/// open.
pub fn key(s: &mut State, ev: &rune::KeyEvent) -> bool {
    let Some(current) = s.preview_image.as_ref() else {
        return false;
    };
    let delta: isize = match ev.key {
        rune::Key::Left => -1,
        rune::Key::Right => 1,
        _ => return false,
    };
    let images: Vec<PathBuf> = s
        .attachments
        .iter()
        .filter(|p| Asset::image_format(p).is_some())
        .cloned()
        .collect();
    if images.len() <= 1 {
        return true;
    }
    if let Some(at) = images.iter().position(|p| p == current) {
        let next = (at as isize + delta).rem_euclid(images.len() as isize) as usize;
        s.preview_image = Some(images[next].clone());
    }
    true
}

/// Full-size preview modal for an attached image, opened by clicking a
/// thumbnail in the composer and closed with Escape or clicking outside.
pub fn lightbox(s: &State, theme: Theme, width: f32, height: f32) -> Option<El> {
    let current = s.preview_image.as_ref()?;
    let t = theme.palette();
    let images: Vec<PathBuf> = s
        .attachments
        .iter()
        .filter(|p| Asset::image_format(p).is_some())
        .cloned()
        .collect();
    let index = images.iter().position(|p| p == current);
    let (pixels, orig_w, orig_h) = decode_cached(current, FULL_EDGE)?;
    let max_w = (width - 120.).clamp(240., 1080.);
    let max_h = (height - 160.).clamp(200., 740.);
    let scale = (max_w / orig_w.max(1) as f32)
        .min(max_h / orig_h.max(1) as f32)
        .min(1.);
    let draw_w = (orig_w as f32 * scale).max(120.);
    let draw_h = (orig_h as f32 * scale).max(90.);

    let mut title = format!("{} · {orig_w}×{orig_h}", display_name(current));
    if let Some(at) = index
        && images.len() > 1
    {
        title = format!("{} / {} · {title}", at + 1, images.len());
    }

    let mut head = row()
        .w_full()
        .h(38.)
        .px(12.)
        .items_center()
        .gap(8.)
        .border_sides([0., 0., 1., 0.], t.line_1)
        .child(
            text(title)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        );
    if let Some(at) = index
        && images.len() > 1
    {
        let prev_path = images[(at + images.len() - 1) % images.len()].clone();
        let next_path = images[(at + 1) % images.len()].clone();
        head = head
            .child(
                controls::button(
                    row().size(24., 24.).center(),
                    "image-preview-prev",
                    language::desktop("Previous image", "Imagen anterior"),
                    t,
                )
                .on_press(move |s: &mut State| s.preview_image = Some(prev_path.clone()))
                .child(
                    icon(&icons::RIGHT, 12.)
                        .rotate(std::f32::consts::PI)
                        .color(t.ink_2),
                ),
            )
            .child(
                controls::button(
                    row().size(24., 24.).center(),
                    "image-preview-next",
                    language::desktop("Next image", "Imagen siguiente"),
                    t,
                )
                .on_press(move |s: &mut State| s.preview_image = Some(next_path.clone()))
                .child(icon(&icons::RIGHT, 12.).color(t.ink_2)),
            );
    }
    let close_label = language::desktop("Close preview", "Cerrar vista previa");
    head = head.child(
        controls::button(
            row().size(24., 24.).center(),
            "image-preview-close",
            close_label,
            t,
        )
        .on_press(|s: &mut State| s.preview_image = None)
        .child(icon(&icons::CLOSE, 13.).color(t.ink_2)),
    );

    let card = Elevation::Float.apply(
        col()
            .key("image-preview-card")
            .w((draw_w + 24.).max(320.))
            .radius(radius::XL)
            .fill(t.surface_float)
            .border(1., t.line_2)
            .clip_rounded(radius::XL)
            .role("dialog")
            .label(language::desktop("Image preview", "Vista previa de imagen"))
            .child(head)
            .child(
                row().w_full().center().padding(12.).child(
                    el().size(draw_w, draw_h)
                        .radius(radius::MD)
                        .clip_rounded(radius::MD)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                ),
            )
            .modal_tx(true, |s: &mut State, _| s.preview_image = None),
        theme,
    );

    Some(
        col()
            .key("image-preview-layer")
            .absolute(0., 0.)
            .size(width, height)
            .center()
            .fill(t.scrim)
            .child(card),
    )
}
