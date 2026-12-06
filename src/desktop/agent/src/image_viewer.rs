//! Unified full-screen image viewer for Moxen Desktop, matching the TUI's
//! viewer operations (zoom 1×–16×, drag and keyboard pan, stepping through a
//! set, original dimensions and byte size, open externally, and Escape/close).
//!
//! Shared across all image surfaces: user-uploaded transcript thumbnails,
//! Read-tool images, standalone reply images, `moxen-ui` images/blends, and
//! composer draft attachments.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use moxen_agent_data::{
    attachments::{Asset, Image, ImageFormat, Picture},
    language,
    model::ThreadSource,
};
use moxen_ui::{
    Theme, controls, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{
    Color, Drag, El, Key, KeyEvent, MagnifyEvent, Phase, Tx, WheelEvent, col, el, icon, row, text,
};

use crate::state::State;

/// Pixel cap when decoding images for full-screen zoom inspection.
const VIEWER_EDGE: u32 = 2400;
const TOP_CLEARANCE: f32 = 44.;
const HEADER_H: f32 = 46.;
const FOOTER_H: f32 = 32.;
const MIN_ZOOM: f32 = 1.0;
const MAX_ZOOM: f32 = 16.0;

/// Where a viewed image's pixels come from.
#[derive(Clone)]
pub enum ImageSource {
    /// Local file on disk (composer attachments).
    File(PathBuf),
    /// Server-managed attachment or reply picture (`Picture::Stored` / `Picture::Reply`).
    Server(Picture),
    /// Pre-processed in-memory pixels (`moxen-ui` cropped/annotated/blended output).
    Rendered {
        id: u64,
        pixels: rune::Pixels,
        width: u32,
        height: u32,
        bytes: Option<usize>,
        open_path: Option<PathBuf>,
        png: Option<Arc<Vec<u8>>>,
    },
}

impl std::fmt::Debug for ImageSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Server(pic) => f.debug_tuple("Server").field(pic).finish(),
            Self::Rendered {
                id, width, height, ..
            } => f
                .debug_struct("Rendered")
                .field("id", id)
                .field("width", width)
                .field("height", height)
                .finish(),
        }
    }
}

impl PartialEq for ImageSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            (Self::Server(a), Self::Server(b)) => a == b,
            (Self::Rendered { id: a, .. }, Self::Rendered { id: b, .. }) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewedImage {
    pub label: String,
    pub source: ImageSource,
}

/// Active full-screen image viewer state.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageViewer {
    pub images: Vec<ViewedImage>,
    pub index: usize,
    pub zoom: f32,
    /// Pan offsets in fractions of the scaled image from its centre (exact match
    /// to TUI's `ImageViewport`).
    pub pan_x: f32,
    pub pan_y: f32,
    drag_origin: Option<(f32, f32)>,
    canvas: (f32, f32),
}

impl ImageViewer {
    pub fn open(images: Vec<ViewedImage>, index: usize) -> Option<Self> {
        if images.is_empty() {
            return None;
        }
        Some(Self {
            index: index.min(images.len() - 1),
            images,
            zoom: MIN_ZOOM,
            pan_x: 0.0,
            pan_y: 0.0,
            drag_origin: None,
            canvas: (1200., 800.),
        })
    }

    pub fn current(&self) -> Option<&ViewedImage> {
        self.images.get(self.index)
    }

    pub fn step(&mut self, delta: isize) {
        if self.images.len() <= 1 {
            return;
        }
        let next = (self.index as isize + delta).clamp(0, self.images.len() as isize - 1) as usize;
        if next != self.index {
            self.index = next;
            self.reset_fit();
        }
    }

    pub fn reset_fit(&mut self) {
        self.zoom = MIN_ZOOM;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag_origin = None;
    }

    pub fn zoom_by(&mut self, factor: f32, orig: (u32, u32)) {
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.clamp_pan(orig);
    }

    pub fn zoom_actual(&mut self, orig: (u32, u32)) {
        let (cw, ch) = self.canvas;
        let fit = fit_scale(orig.0, orig.1, (cw - 32.).max(1.), (ch - 32.).max(1.));
        let actual = if fit > 0. { 1.0 / fit } else { 1.0 };
        self.zoom = actual.clamp(MIN_ZOOM, MAX_ZOOM);
        self.clamp_pan(orig);
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32, orig: (u32, u32)) {
        self.pan_x += dx;
        self.pan_y += dy;
        self.clamp_pan(orig);
    }

    fn clamp_pan(&mut self, orig: (u32, u32)) {
        let g = image_geometry(
            orig.0,
            orig.1,
            self.canvas.0,
            self.canvas.1,
            self.zoom,
            self.pan_x,
            self.pan_y,
        );
        self.pan_x = g.pan_x;
        self.pan_y = g.pan_y;
    }
}

/// Computed image placement inside the viewer canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub draw_w: f32,
    pub draw_h: f32,
    pub left: f32,
    pub top: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

fn fit_scale(orig_w: u32, orig_h: u32, avail_w: f32, avail_h: f32) -> f32 {
    let w = orig_w.max(1) as f32;
    let h = orig_h.max(1) as f32;
    (avail_w / w).min(avail_h / h)
}

/// Scale the fitted image before clipping it to the canvas, clamping pan offsets
/// so the image never drifts past the viewport edges (matching TUI `imageGeometry`).
pub fn image_geometry(
    orig_w: u32,
    orig_h: u32,
    canvas_w: f32,
    canvas_h: f32,
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
) -> Geometry {
    let canvas_w = canvas_w.max(1.);
    let canvas_h = canvas_h.max(1.);
    let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
    // Leave 16 pt breathing room on each edge at 100% Fit; zooming expands across the full canvas.
    let fit = fit_scale(
        orig_w,
        orig_h,
        (canvas_w - 32.).max(1.),
        (canvas_h - 32.).max(1.),
    );
    let draw_w = (orig_w.max(1) as f32 * fit * zoom).max(1.);
    let draw_h = (orig_h.max(1) as f32 * fit * zoom).max(1.);
    let limit_x = ((draw_w - canvas_w) / (2. * draw_w)).max(0.);
    let limit_y = ((draw_h - canvas_h) / (2. * draw_h)).max(0.);
    let pan_x = if limit_x == 0. {
        0.
    } else {
        pan_x.clamp(-limit_x, limit_x)
    };
    let pan_y = if limit_y == 0. {
        0.
    } else {
        pan_y.clamp(-limit_y, limit_y)
    };
    let left = (canvas_w - draw_w) * 0.5 - pan_x * draw_w;
    let top = (canvas_h - draw_h) * 0.5 - pan_y * draw_h;
    Geometry {
        draw_w,
        draw_h,
        left,
        top,
        pan_x,
        pan_y,
    }
}

/// Human-friendly display name for a local or pasted image path.
pub fn display_name(path: &Path) -> String {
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

fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.).replace(".0 KB", " KB")
    } else {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.)).replace(".0 MB", " MB")
    }
}

type DecodedInfo = Option<(rune::Pixels, u32, u32, Option<usize>)>;

fn decode_file_cached(path: &Path, edge: u32) -> DecodedInfo {
    thread_local! {
        static CACHE: RefCell<HashMap<(PathBuf, u32), DecodedInfo>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((path.to_path_buf(), edge))
            .or_insert_with(|| {
                let format = Asset::image_format(path)?;
                let bytes = std::fs::read(path).ok()?;
                let len = bytes.len();
                let (w, h, rgba, orig_w, orig_h) =
                    Image::from_bytes(format, bytes).rgba_with_size(edge)?;
                Some((
                    rune::Pixels::from_rgba(w, h, rgba),
                    orig_w,
                    orig_h,
                    Some(len),
                ))
            })
            .clone()
    })
}

pub fn decode_server_cached(image: &Arc<Image>, edge: u32) -> DecodedInfo {
    thread_local! {
        static CACHE: RefCell<HashMap<(u64, u32), DecodedInfo>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((image.id, edge))
            .or_insert_with(|| {
                let (w, h, rgba, orig_w, orig_h) = image.rgba_with_size(edge)?;
                Some((
                    rune::Pixels::from_rgba(w, h, rgba),
                    orig_w,
                    orig_h,
                    Some(image.bytes.len()),
                ))
            })
            .clone()
    })
}

fn resolve(item: &ViewedImage, source: &dyn ThreadSource) -> DecodedInfo {
    match &item.source {
        ImageSource::File(path) => decode_file_cached(path, VIEWER_EDGE),
        ImageSource::Server(pic) => {
            let img = source.image(pic)?.ok()?;
            decode_server_cached(&img, VIEWER_EDGE)
        }
        ImageSource::Rendered {
            pixels,
            width,
            height,
            bytes,
            ..
        } => Some((pixels.clone(), *width, *height, *bytes)),
    }
}

fn extension_for(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Bmp => "bmp",
    }
}

/// Opens the currently viewed image in the operating system's default viewer.
pub fn open_externally(s: &mut State) {
    let Some(item) = s.viewer.as_ref().and_then(ImageViewer::current).cloned() else {
        return;
    };
    let path = match &item.source {
        ImageSource::File(path) => Some(path.clone()),
        ImageSource::Server(pic) => s
            .source
            .server()
            .image(pic)
            .and_then(|res| res.ok())
            .and_then(|img| write_temp_image(img.id, extension_for(img.format), &img.bytes).ok()),
        ImageSource::Rendered {
            id, open_path, png, ..
        } => {
            if let Some(path) = open_path {
                Some(path.clone())
            } else if let Some(bytes) = png {
                write_temp_image(*id, "png", bytes).ok()
            } else {
                None
            }
        }
    };
    let Some(path) = path else {
        return;
    };
    let _ = launch_external(&path);
}

fn write_temp_image(id: u64, ext: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("moxen-agent-viewer");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("image-{id}.{ext}"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

fn launch_external(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
    }
    Ok(())
}

/// Keyboard controls while the full-screen image viewer is open.
pub fn key(s: &mut State, ev: &KeyEvent) -> bool {
    if s.viewer.is_none() || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    let orig = s
        .viewer
        .as_ref()
        .and_then(ImageViewer::current)
        .and_then(|item| resolve(item, s.source.server()))
        .map(|(_, w, h, _)| (w, h))
        .unwrap_or((1, 1));
    let Some(viewer) = s.viewer.as_mut() else {
        return false;
    };
    match &ev.key {
        Key::Left if !ev.mods.shift && viewer.images.len() > 1 => viewer.step(-1),
        Key::Right if !ev.mods.shift && viewer.images.len() > 1 => viewer.step(1),
        Key::Left => {
            let d = -0.1 / viewer.zoom;
            viewer.pan_by(d, 0., orig);
        }
        Key::Right => {
            let d = 0.1 / viewer.zoom;
            viewer.pan_by(d, 0., orig);
        }
        Key::Up => {
            let d = -0.1 / viewer.zoom;
            viewer.pan_by(0., d, orig);
        }
        Key::Down => {
            let d = 0.1 / viewer.zoom;
            viewer.pan_by(0., d, orig);
        }
        Key::Text(ch) if ch == "+" || ch == "=" => viewer.zoom_by(1.25, orig),
        Key::Text(ch) if ch == "-" || ch == "_" => viewer.zoom_by(0.8, orig),
        Key::Text(ch) if ch == "0" => viewer.reset_fit(),
        Key::Text(ch) if ch == "1" => viewer.zoom_actual(orig),
        Key::Text(ch) if ch.eq_ignore_ascii_case("o") => open_externally(s),
        _ => return false,
    }
    true
}

/// Contained image viewer overlay below the window titlebar so the macOS
/// traffic lights stay untouched and controls frame the picture cleanly.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> Option<El> {
    let viewer = s.viewer.as_ref()?;
    let current = viewer.current()?;
    let t = theme.palette();
    let scrim_h = (height - TOP_CLEARANCE).max(1.);
    let card_w = (width - 56.)
        .clamp(360., 1260.)
        .min((width - 16.).max(240.));
    let card_h = (scrim_h - 36.)
        .clamp(280., 860.)
        .min((scrim_h - 12.).max(200.));
    let canvas_w = card_w.max(1.);
    let canvas_h = (card_h - HEADER_H - FOOTER_H).max(1.);
    let decoded = resolve(current, s.source.server());
    let (orig_w, orig_h, byte_len) = match &decoded {
        Some((_, w, h, bytes)) => (*w, *h, *bytes),
        None => (1, 1, None),
    };

    let detail = match (&decoded, byte_len) {
        (Some(_), Some(bytes)) => format!("{orig_w}×{orig_h} · {}", format_bytes(bytes)),
        (Some(_), None) => format!("{orig_w}×{orig_h}"),
        (None, _) => language::desktop("Loading image…", "Cargando imagen…").to_string(),
    };

    let mut head = row()
        .key("image-viewer-header")
        .w_full()
        .h(HEADER_H)
        .px(14.)
        .items_center()
        .gap(10.)
        .fill(t.surface_float)
        .border_sides([0., 0., 1., 0.], t.line_1);

    if viewer.images.len() > 1 {
        let can_prev = viewer.index > 0;
        let can_next = viewer.index + 1 < viewer.images.len();
        let stepper = row()
            .h(28.)
            .px(3.)
            .items_center()
            .gap(2.)
            .radius(radius::FULL)
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(
                controls::button(
                    row().size(22., 22.).center().radius(radius::FULL),
                    "image-viewer-prev",
                    language::desktop("Previous image", "Imagen anterior"),
                    t,
                )
                .radius(radius::FULL)
                .disabled(!can_prev)
                .on_press(|s: &mut State| {
                    if let Some(v) = s.viewer.as_mut() {
                        v.step(-1);
                    }
                })
                .child(
                    icon(&icons::RIGHT, 11.)
                        .rotate(std::f32::consts::PI)
                        .color(if can_prev { t.ink_2 } else { t.ink_disabled }),
                ),
            )
            .child(
                text(format!("{} / {}", viewer.index + 1, viewer.images.len()))
                    .key("image-viewer-counter")
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_2)
                    .px(4.)
                    .nowrap(),
            )
            .child(
                controls::button(
                    row().size(22., 22.).center().radius(radius::FULL),
                    "image-viewer-next",
                    language::desktop("Next image", "Imagen siguiente"),
                    t,
                )
                .radius(radius::FULL)
                .disabled(!can_next)
                .on_press(|s: &mut State| {
                    if let Some(v) = s.viewer.as_mut() {
                        v.step(1);
                    }
                })
                .child(icon(&icons::RIGHT, 11.).color(if can_next {
                    t.ink_2
                } else {
                    t.ink_disabled
                })),
            );
        head = head.child(stepper);
    }

    head = head
        .child(
            text(current.label.clone())
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .shrink()
                .truncate(),
        )
        .child(
            text(detail)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3)
                .nowrap(),
        )
        .child(el().grow(1.));

    let pct = format!("{}%", (viewer.zoom * 100.).round() as i32);
    let zoom_group = row()
        .h(28.)
        .px(3.)
        .items_center()
        .gap(2.)
        .radius(radius::FULL)
        .fill(t.overlay_hover)
        .border(1., t.line_1)
        .child(
            controls::button(
                row().size(22., 22.).center().radius(radius::FULL),
                "image-viewer-zoom-out",
                language::desktop("Zoom out", "Alejar"),
                t,
            )
            .radius(radius::FULL)
            .disabled(viewer.zoom <= MIN_ZOOM + 0.001)
            .on_press(move |s: &mut State| {
                if let Some(v) = s.viewer.as_mut() {
                    v.canvas = (canvas_w, canvas_h);
                    v.zoom_by(0.8, (orig_w, orig_h));
                }
            })
            .child(text("−").font(type_::UI_MEDIUM).color(
                if viewer.zoom <= MIN_ZOOM + 0.001 {
                    t.ink_disabled
                } else {
                    t.ink_2
                },
            )),
        )
        .child(
            controls::button(
                row().h(22.).px(6.).center().radius(radius::FULL),
                "image-viewer-zoom-reset",
                language::desktop("Reset zoom to fit", "Restablecer zoom"),
                t,
            )
            .radius(radius::FULL)
            .on_press(|s: &mut State| {
                if let Some(v) = s.viewer.as_mut() {
                    v.reset_fit();
                }
            })
            .child(
                text(pct)
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_1)
                    .nowrap(),
            ),
        )
        .child(
            controls::button(
                row().size(22., 22.).center().radius(radius::FULL),
                "image-viewer-zoom-in",
                language::desktop("Zoom in", "Acercar"),
                t,
            )
            .radius(radius::FULL)
            .disabled(viewer.zoom >= MAX_ZOOM - 0.001)
            .on_press(move |s: &mut State| {
                if let Some(v) = s.viewer.as_mut() {
                    v.canvas = (canvas_w, canvas_h);
                    v.zoom_by(1.25, (orig_w, orig_h));
                }
            })
            .child(text("+").font(type_::UI_MEDIUM).color(
                if viewer.zoom >= MAX_ZOOM - 0.001 {
                    t.ink_disabled
                } else {
                    t.ink_2
                },
            )),
        );

    head = head
        .child(zoom_group)
        .child(
            controls::button(
                row().h(28.).px(10.).center().gap(5.).radius(radius::FULL),
                "image-viewer-open",
                language::desktop("Open in default app", "Abrir en la app predeterminada"),
                t,
            )
            .radius(radius::FULL)
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .on_press(open_externally)
            .child(icon(&icons::EXTERNAL, 12.).color(t.ink_2))
            .child(
                text(language::desktop("Open", "Abrir"))
                    .font(type_::MICRO)
                    .color(t.ink_1)
                    .nowrap(),
            ),
        )
        .child(
            controls::button(
                row().size(28., 28.).center().radius(radius::FULL),
                "image-viewer-close",
                language::desktop("Close image viewer", "Cerrar visor de imágenes"),
                t,
            )
            .radius(radius::FULL)
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .on_press(|s: &mut State| s.viewer = None)
            .child(icon(&icons::CLOSE, 13.).color(t.ink_2)),
        );

    let mut canvas = el()
        .key("image-viewer-canvas")
        .w(canvas_w)
        .h(canvas_h)
        .fill(t.surface_sunk)
        .clip_rounded(0.)
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let Some(v) = s.viewer.as_mut() else {
                return;
            };
            v.canvas = (canvas_w, canvas_h);
            match drag.phase {
                Phase::Down => {
                    if drag.clicks == 2 {
                        if v.zoom > 1.05 {
                            v.reset_fit();
                        } else {
                            v.zoom_by(2.5, (orig_w, orig_h));
                        }
                        v.drag_origin = None;
                    } else {
                        v.drag_origin = Some((v.pan_x, v.pan_y));
                    }
                }
                Phase::Move => {
                    if let Some((ox, oy)) = v.drag_origin {
                        let g = image_geometry(orig_w, orig_h, canvas_w, canvas_h, v.zoom, ox, oy);
                        v.pan_x = ox - drag.dx / g.draw_w.max(1.);
                        v.pan_y = oy - drag.dy / g.draw_h.max(1.);
                        v.clamp_pan((orig_w, orig_h));
                    }
                }
                Phase::Up => {
                    v.drag_origin = None;
                    if drag.clicks == 1 && drag.dx.abs() < 4. && drag.dy.abs() < 4. {
                        let g = image_geometry(
                            orig_w, orig_h, canvas_w, canvas_h, v.zoom, v.pan_x, v.pan_y,
                        );
                        let inside_picture = drag.x >= g.left
                            && drag.x <= g.left + g.draw_w
                            && drag.y >= g.top
                            && drag.y <= g.top + g.draw_h;
                        if !inside_picture {
                            s.viewer = None;
                        }
                    }
                }
            }
        })
        .on_wheel(move |s: &mut State, ev: WheelEvent, _tx: &mut Tx| {
            let Some(v) = s.viewer.as_mut() else {
                return false;
            };
            v.canvas = (canvas_w, canvas_h);
            if ev.precise && !ev.mods.cmd && v.zoom > MIN_ZOOM + 0.01 {
                let g =
                    image_geometry(orig_w, orig_h, canvas_w, canvas_h, v.zoom, v.pan_x, v.pan_y);
                v.pan_by(
                    -ev.dx / g.draw_w.max(1.),
                    -ev.dy / g.draw_h.max(1.),
                    (orig_w, orig_h),
                );
            } else if ev.dy.abs() > 0.01 {
                let factor = if ev.dy > 0. { 1.25 } else { 0.8 };
                v.zoom_by(factor, (orig_w, orig_h));
            }
            true
        })
        .on_magnify(move |s: &mut State, ev: MagnifyEvent, _tx: &mut Tx| {
            let Some(v) = s.viewer.as_mut() else {
                return false;
            };
            v.canvas = (canvas_w, canvas_h);
            let factor = (1.0 + ev.delta).clamp(0.5, 2.0);
            v.zoom_by(factor, (orig_w, orig_h));
            true
        });

    if let Some((pixels, w, h, _)) = decoded {
        let g = image_geometry(
            w,
            h,
            canvas_w,
            canvas_h,
            viewer.zoom,
            viewer.pan_x,
            viewer.pan_y,
        );
        canvas = canvas.child(
            el().key("image-viewer-picture")
                .absolute(g.left, g.top)
                .size(g.draw_w, g.draw_h)
                .pixels_fit(&pixels, rune::SurfaceFit::Fit),
        );
    } else {
        canvas = canvas.child(
            row().w(canvas_w).h(canvas_h).center().child(
                text(language::desktop("Loading image…", "Cargando imagen…"))
                    .font(type_::UI)
                    .color(t.ink_3),
            ),
        );
    }

    let hint = if viewer.images.len() > 1 {
        language::desktop(
            "Drag to pan · Scroll or +/− to zoom · 0 fit · 1 actual · ←/→ step · O open · Esc close",
            "Arrastra para mover · Rueda o +/− zoom · 0 ajustar · 1 real · ←/→ pasar · O abrir · Esc cerrar",
        )
    } else {
        language::desktop(
            "Drag to pan · Scroll or +/− to zoom · 0 fit · 1 actual · O open · Esc close",
            "Arrastra para mover · Rueda o +/− zoom · 0 ajustar · 1 real · O abrir · Esc cerrar",
        )
    };
    let footer = row()
        .w_full()
        .h(FOOTER_H)
        .px(14.)
        .center()
        .fill(t.surface_float)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(text(hint).font(type_::MICRO).color(t.ink_3).truncate());

    let frame = Elevation::Modal.apply(
        col()
            .key("image-viewer-card")
            .size(card_w, card_h)
            .radius(radius::XL)
            .border(1., t.line_2)
            .clip_rounded(radius::XL)
            .on_press(|_: &mut State| {})
            .child(head)
            .child(canvas)
            .child(footer),
        theme,
    );

    let scrim_bg = if matches!(theme, Theme::Light) {
        Color::BLACK.alpha(0.32)
    } else {
        Color::BLACK.alpha(0.62)
    };

    Some(
        row()
            .key("image-viewer-layer")
            .absolute(0., TOP_CLEARANCE)
            .size(width, scrim_h)
            .center()
            .fill(scrim_bg)
            .role("dialog")
            .label(language::desktop("Image viewer", "Visor de imágenes"))
            .on_press(|s: &mut State| s.viewer = None)
            .modal_tx(false, |s: &mut State, _| s.viewer = None)
            .child(frame),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_fits_scales_and_clamps_pan_like_tui() {
        // 1000x500 image in a 832x632 canvas (avail 800x600 -> fit = 0.8 -> 800x400).
        let fit = image_geometry(1000, 500, 832., 632., 1.0, 0.5, 0.5);
        assert!((fit.draw_w - 800.).abs() < 0.01);
        assert!((fit.draw_h - 400.).abs() < 0.01);
        assert_eq!(fit.pan_x, 0.0, "cannot pan while image fits inside canvas");
        assert_eq!(fit.pan_y, 0.0);

        // At 2x zoom: 1600x800 in 832x632 -> limit_x = (1600 - 832) / 3200 = 0.24.
        let zoomed = image_geometry(1000, 500, 832., 632., 2.0, 0.9, -0.9);
        assert!((zoomed.draw_w - 1600.).abs() < 0.01);
        assert!((zoomed.draw_h - 800.).abs() < 0.01);
        assert!((zoomed.pan_x - (1600. - 832.) / 3200.).abs() < 1e-4);
        assert!((zoomed.pan_y + (800. - 632.) / 1600.).abs() < 1e-4);
    }

    #[test]
    fn viewer_steps_clamps_zoom_and_accepts_rendered_pixels() {
        let px = rune::Pixels::from_rgba(2, 2, vec![255; 16]);
        let set = vec![
            ViewedImage {
                label: "Before".into(),
                source: ImageSource::Rendered {
                    id: 1,
                    pixels: px.clone(),
                    width: 200,
                    height: 100,
                    bytes: Some(1024),
                    open_path: None,
                    png: None,
                },
            },
            ViewedImage {
                label: "After".into(),
                source: ImageSource::Rendered {
                    id: 2,
                    pixels: px,
                    width: 200,
                    height: 100,
                    bytes: None,
                    open_path: None,
                    png: None,
                },
            },
        ];
        let mut viewer = ImageViewer::open(set, 0).expect("viewer");
        viewer.zoom_by(2.0, (200, 100));
        assert_eq!(viewer.zoom, 2.0);
        viewer.step(1);
        assert_eq!(viewer.index, 1);
        assert_eq!(viewer.zoom, 1.0, "step resets zoom to fit");
        viewer.step(5);
        assert_eq!(viewer.index, 1, "step clamps at end");
    }
}
