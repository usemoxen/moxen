//! Composer attachments: image files render as wrapping thumbnail previews
//! above the prompt (clicking opens the full-screen image viewer with the
//! draft's image set), while non-image files stay compact chips beside them.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
};

use moxen_agent_data::{
    attachments::{Asset, Image},
    language,
};
use moxen_ui::{Theme, controls, icons, tokens::radius};
use rune::{Color, El, el, icon, row};

use crate::{
    image_viewer::{self, ImageSource, ImageViewer, ViewedImage},
    state::State,
};

/// Side length of one composer image thumbnail tile, in points.
const THUMB: f32 = 56.;
/// Pixel cap when decoding a thumbnail (2× Retina for 56 pt = 112 px; 200 px
/// stays sharp with headroom).
const THUMB_EDGE: u32 = 200;

type Decoded = Option<rune::Pixels>;

fn decode_thumb(path: &Path) -> Decoded {
    thread_local! {
        static CACHE: RefCell<HashMap<PathBuf, Decoded>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                let format = Asset::image_format(path)?;
                let bytes = std::fs::read(path).ok()?;
                let (w, h, rgba) = Image::from_bytes(format, bytes).rgba(THUMB_EDGE)?;
                Some(rune::Pixels::from_rgba(w, h, rgba))
            })
            .clone()
    })
}

/// Wrapping strip of attachments shown above the composer prompt: image files
/// render as thumbnail tiles that open the full-screen viewer on click; other
/// files render as compact chips.
pub fn strip(attachments: &[PathBuf], theme: Theme) -> El {
    let t = theme.palette();
    let image_set: Vec<ViewedImage> = attachments
        .iter()
        .filter(|path| Asset::image_format(path).is_some())
        .map(|path| ViewedImage {
            label: image_viewer::display_name(path),
            source: ImageSource::File(path.clone()),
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
        if is_image && let Some(pixels) = decode_thumb(path) {
            let name = image_viewer::display_name(path);
            let remove_label = crate::words::remove_file(&name);
            let preview_label = format!(
                "{} ({name})",
                language::desktop("Preview image", "Ver imagen")
            );
            let set = image_set.clone();
            let open_at = image_index;
            image_index += 1;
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
