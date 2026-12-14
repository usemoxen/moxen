//! Native Rune renderer for `moxen-ui` blocks in the desktop transcript.
//!
//! Renders every declarative `moxen-ui` node natively using theme palette
//! tokens, crisp tabular figures, antialiased HiDPI curves/sparklines,
//! interactive draggable before/after wipe curtains, interactive tabs,
//! disclosures, sortable tables, layered graphs, and click-to-open integration
//! with the unified full-screen image viewer.

use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    path::Path,
    sync::Arc,
};

use moxen_agent_data::{
    attachments::Picture,
    language,
    uiblock::{
        BlendMode, GraphDirection, ProcessedImage, TableAlign, UiBadge, UiBar, UiBlock,
        UiCalloutTone, UiColor, UiGraphEdge, UiGraphNode, UiImage, UiKeyValueRow, UiMetric, UiNode,
        UiOp, UiSeries, UiState, UiStatusRow, UiTabItem, UiTableCell, UiTableColumn,
        UiTimelineItem, apply_ops, blend_images, graph_layers, raster_series_chart,
        raster_sparkline,
    },
};
use moxen_ui::{
    Palette, Theme, controls, icons,
    tokens::{radius, type_},
};
use rune::{Color, Drag, El, Phase, Tx, col, el, icon, row, text};

use crate::{
    image_viewer::{self, ImageSource, ImageViewer, ViewedImage},
    state::State,
};

/// Per-thread interactive state for `moxen-ui` widgets (blend mode overrides,
/// wipe split positions, active tabs, disclosures, and table sort state).
#[derive(Clone, Debug, Default)]
pub struct UiBlockState {
    pub blend_override: HashMap<String, BlendView>,
    pub wipe_split: HashMap<String, f32>,
    pub active_tab: HashMap<String, usize>,
    pub collapse_open: HashMap<String, bool>,
    pub table_sort: HashMap<String, (usize, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendView {
    Wipe,
    Overlay,
    Difference,
    A,
    B,
}

const SERIES_PALETTE: [UiColor; 6] = [
    UiColor::Blue,
    UiColor::Green,
    UiColor::Yellow,
    UiColor::Red,
    UiColor::White,
    UiColor::Black,
];

fn color_of(color: Option<UiColor>, t: Palette) -> Color {
    match color {
        Some(UiColor::Red) => t.state_fail,
        Some(UiColor::Yellow) => t.state_wait,
        Some(UiColor::Green) => t.diff_add,
        Some(UiColor::White) => t.ink_1,
        Some(UiColor::Black) => t.ink_3,
        Some(UiColor::Blue) | None => t.accent,
    }
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let enc = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (enc * 255.0).round().clamp(0.0, 255.0) as u8
}

fn color_to_rgb(c: Color) -> [u8; 3] {
    [
        linear_to_srgb_u8(c.r),
        linear_to_srgb_u8(c.g),
        linear_to_srgb_u8(c.b),
    ]
}

fn state_visual(state: UiState, t: Palette) -> (&'static str, Color) {
    match state {
        UiState::Live => ("●", t.accent),
        UiState::Held => ("○", t.state_wait),
        UiState::Broken => ("!", t.state_fail),
        UiState::Next => ("☐", t.ink_3),
        UiState::Done => ("✓", t.diff_add),
    }
}

fn callout_visual(tone: UiCalloutTone, t: Palette) -> (&'static str, Color) {
    match tone {
        UiCalloutTone::Info => ("ℹ", t.accent),
        UiCalloutTone::Warn => ("⚠", t.state_wait),
        UiCalloutTone::Danger => ("✕", t.state_fail),
        UiCalloutTone::Success => ("✓", t.diff_add),
    }
}

fn format_value(value: f64) -> String {
    if value.fract().abs() < 1e-6 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

/// Compact axis tick label: avoids awkward decimals like `948.5ms` on large
/// scales while preserving precision for small ranges (`0.05`..`9.9`).
fn format_axis_value(value: f64, span: f64) -> String {
    if span >= 20.0 || value.abs() >= 100.0 || value.fract().abs() < 1e-6 {
        format_with_commas(value.round() as i64)
    } else {
        format!("{value:.1}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn format_with_commas(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = digits.len();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn hash_ops(ops: &[UiOp]) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{ops:?}").hash(&mut h);
    h.finish()
}

type CachedRender = Option<(rune::Pixels, u32, u32, Option<Arc<Vec<u8>>>)>;
type RenderedPixels = (u64, rune::Pixels, u32, u32, Option<Arc<Vec<u8>>>);

fn processed_image_cached(s: &State, img: &UiImage) -> Option<RenderedPixels> {
    let source = Picture::Reply {
        thread: s.thread.source_id,
        path: img.src.clone(),
    };
    let raw = s.source.server().image(&source)?.ok()?;
    if img.ops.is_empty() {
        let (pixels, w, h, _) = image_viewer::decode_server_cached(&raw, 1600)?;
        return Some((raw.id, pixels, w, h, None));
    }
    let ops_hash = hash_ops(&img.ops);
    let cache_id = raw.id.wrapping_mul(31).wrapping_add(ops_hash);
    thread_local! {
        static CACHE: RefCell<HashMap<(u64, u64), CachedRender>> = RefCell::new(HashMap::new());
    }
    let res = CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((raw.id, ops_hash))
            .or_insert_with(|| {
                let processed = apply_ops(&raw, &img.ops)?;
                let png = processed.to_png().map(Arc::new);
                let pixels =
                    rune::Pixels::from_rgba(processed.width, processed.height, processed.rgba);
                Some((pixels, processed.width, processed.height, png))
            })
            .clone()
    })?;
    Some((cache_id, res.0, res.1, res.2, res.3))
}

fn processed_raw(s: &State, img: &UiImage) -> Option<(u64, ProcessedImage)> {
    let source = Picture::Reply {
        thread: s.thread.source_id,
        path: img.src.clone(),
    };
    let raw = s.source.server().image(&source)?.ok()?;
    let ops_hash = hash_ops(&img.ops);
    let key = raw.id.wrapping_mul(31).wrapping_add(ops_hash);
    let processed = apply_ops(&raw, &img.ops)?;
    Some((key, processed))
}

fn processed_blend_cached(
    s: &State,
    a: &UiImage,
    b: &UiImage,
    mode: BlendMode,
    param: f64,
) -> Option<RenderedPixels> {
    let src_a = Picture::Reply {
        thread: s.thread.source_id,
        path: a.src.clone(),
    };
    let src_b = Picture::Reply {
        thread: s.thread.source_id,
        path: b.src.clone(),
    };
    let raw_a = s.source.server().image(&src_a)?.ok()?;
    let raw_b = s.source.server().image(&src_b)?.ok()?;
    let mut h = DefaultHasher::new();
    (
        raw_a.id,
        raw_b.id,
        hash_ops(&a.ops),
        hash_ops(&b.ops),
        mode,
        (param * 1000.0).round() as i64,
    )
        .hash(&mut h);
    let key = h.finish();
    thread_local! {
        static BLEND_CACHE: RefCell<HashMap<u64, CachedRender>> = RefCell::new(HashMap::new());
    }
    let res = BLEND_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let (_, pa) = processed_raw(s, a)?;
                let (_, pb) = processed_raw(s, b)?;
                let out = blend_images(&pa, &pb, mode, param)?;
                let png = out.to_png().map(Arc::new);
                let pixels = rune::Pixels::from_rgba(out.width, out.height, out.rgba);
                Some((pixels, out.width, out.height, png))
            })
            .clone()
    })?;
    Some((key, res.0, res.1, res.2, res.3))
}

fn cached_series_pixels(
    width: u32,
    height: u32,
    series: &[([u8; 3], &[f64])],
    area: bool,
    min: f64,
    max: f64,
    grid_rgb: [u8; 3],
) -> rune::Pixels {
    let mut h = DefaultHasher::new();
    (width, height, area, min.to_bits(), max.to_bits(), grid_rgb).hash(&mut h);
    for (rgb, vals) in series {
        rgb.hash(&mut h);
        vals.len().hash(&mut h);
        for v in *vals {
            v.to_bits().hash(&mut h);
        }
    }
    let key = h.finish();
    thread_local! {
        static SERIES_CACHE: RefCell<HashMap<u64, rune::Pixels>> = RefCell::new(HashMap::new());
    }
    SERIES_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() > 128 {
            map.clear();
        }
        map.entry(key)
            .or_insert_with(|| {
                let out = raster_series_chart(width, height, series, area, min, max, grid_rgb);
                rune::Pixels::from_rgba(out.width, out.height, out.rgba)
            })
            .clone()
    })
}

fn cached_spark_pixels(width: u32, height: u32, values: &[f64], rgb: [u8; 3]) -> rune::Pixels {
    let mut h = DefaultHasher::new();
    (width, height, rgb, values.len()).hash(&mut h);
    for v in values {
        v.to_bits().hash(&mut h);
    }
    let key = h.finish();
    thread_local! {
        static SPARK_CACHE: RefCell<HashMap<u64, rune::Pixels>> = RefCell::new(HashMap::new());
    }
    SPARK_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if map.len() > 256 {
            map.clear();
        }
        map.entry(key)
            .or_insert_with(|| {
                let out = raster_sparkline(width, height, values, rgb);
                rune::Pixels::from_rgba(out.width, out.height, out.rgba)
            })
            .clone()
    })
}

fn default_blend_view(mode: BlendMode) -> BlendView {
    match mode {
        BlendMode::Wipe => BlendView::Wipe,
        BlendMode::Overlay => BlendView::Overlay,
        BlendMode::Difference => BlendView::Difference,
    }
}

/// Builds the full-screen viewer set for every image/blend in a `moxen-ui` block.
fn collect_viewer_set(
    s: &State,
    block_key: &str,
    node: &UiNode,
    path: &str,
    out: &mut Vec<(String, ViewedImage)>,
) {
    match node {
        UiNode::Row { children, .. }
        | UiNode::Column { children, .. }
        | UiNode::Grid { children, .. }
        | UiNode::Card { children, .. }
        | UiNode::Collapse { children, .. } => {
            for (idx, child) in children.iter().enumerate() {
                collect_viewer_set(s, block_key, child, &format!("{path}.{idx}"), out);
            }
        }
        UiNode::Tabs { items, .. } => {
            for (idx, tab) in items.iter().enumerate() {
                collect_viewer_set(s, block_key, &tab.content, &format!("{path}.t{idx}"), out);
            }
        }
        UiNode::Image(img) => {
            let label = img
                .caption
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| image_viewer::display_name(Path::new(&img.src)));
            let source = if img.ops.is_empty() {
                ImageSource::Server(Picture::Reply {
                    thread: s.thread.source_id,
                    path: img.src.clone(),
                })
            } else if let Some((id, pixels, width, height, png)) = processed_image_cached(s, img) {
                let bytes = png.as_ref().map(|p| p.len());
                ImageSource::Rendered {
                    id,
                    pixels,
                    width,
                    height,
                    bytes,
                    open_path: None,
                    png,
                }
            } else {
                ImageSource::Server(Picture::Reply {
                    thread: s.thread.source_id,
                    path: img.src.clone(),
                })
            };
            out.push((path.to_string(), ViewedImage { label, source }));
        }
        UiNode::Blend {
            mode,
            opacity,
            a,
            b,
            caption,
            ..
        } => {
            let state_key = format!("{block_key}:{path}");
            let active = s
                .thread
                .ui
                .blend_override
                .get(&state_key)
                .copied()
                .unwrap_or_else(|| default_blend_view(*mode));
            let split = s.thread.ui.wipe_split.get(&state_key).copied().unwrap_or(
                if *mode == BlendMode::Wipe {
                    (*opacity as f32).clamp(0.05, 0.95)
                } else {
                    0.5
                },
            );
            let label = caption
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| match active {
                    BlendView::Wipe => "Wipe".to_string(),
                    BlendView::Overlay => "Overlay".to_string(),
                    BlendView::Difference => "Difference".to_string(),
                    BlendView::A => image_viewer::display_name(Path::new(&a.src)),
                    BlendView::B => image_viewer::display_name(Path::new(&b.src)),
                });
            let rendered = match active {
                BlendView::Wipe => processed_blend_cached(s, a, b, BlendMode::Wipe, split as f64),
                BlendView::Overlay => processed_blend_cached(s, a, b, BlendMode::Overlay, *opacity),
                BlendView::Difference => {
                    processed_blend_cached(s, a, b, BlendMode::Difference, *opacity)
                }
                BlendView::A => processed_image_cached(s, a),
                BlendView::B => processed_image_cached(s, b),
            };
            let source = if let Some((id, pixels, width, height, png)) = rendered {
                let bytes = png.as_ref().map(|p| p.len());
                ImageSource::Rendered {
                    id,
                    pixels,
                    width,
                    height,
                    bytes,
                    open_path: None,
                    png,
                }
            } else {
                ImageSource::Server(Picture::Reply {
                    thread: s.thread.source_id,
                    path: a.src.clone(),
                })
            };
            out.push((path.to_string(), ViewedImage { label, source }));
        }
        _ => {}
    }
}

/// Renders one parsed `moxen-ui` block inside the desktop transcript.
pub fn view(s: &State, theme: Theme, block_key: &str, block: &UiBlock, column: f32) -> El {
    let mut indexed = Vec::new();
    collect_viewer_set(s, block_key, &block.root, "0", &mut indexed);
    let viewer_set: Vec<ViewedImage> = indexed.iter().map(|(_, item)| item.clone()).collect();
    let positions: HashMap<String, usize> = indexed
        .into_iter()
        .enumerate()
        .map(|(idx, (pos, _))| (pos, idx))
        .collect();
    let ctx = RenderCtx {
        s,
        theme,
        block_key,
        viewer_set: &viewer_set,
        positions: &positions,
    };
    col()
        .key(format!("moxen-ui-{block_key}"))
        .w_full()
        .py(4.)
        .child(render_node(&ctx, &block.root, "0", column.max(200.)))
}

struct RenderCtx<'a> {
    s: &'a State,
    theme: Theme,
    block_key: &'a str,
    viewer_set: &'a [ViewedImage],
    positions: &'a HashMap<String, usize>,
}

fn render_node(ctx: &RenderCtx<'_>, node: &UiNode, pos: &str, width: f32) -> El {
    let t = ctx.theme.palette();
    match node {
        UiNode::Column { gap, children, .. } => {
            let mut out = col().w_full().gap((*gap as f32) * 8.);
            for (idx, child) in children.iter().enumerate() {
                out = out.child(render_node(ctx, child, &format!("{pos}.{idx}"), width));
            }
            out
        }
        UiNode::Row { gap, children, .. } => {
            let gap_px = (*gap as f32) * 8.;
            let total_w: f64 = children
                .iter()
                .map(|c| c.base().weight.unwrap_or(1.0))
                .sum();
            let min_cell = 150.;
            let usable = (width - gap_px * children.len().saturating_sub(1) as f32).max(0.);
            let stack = children.len() > 1 && usable / (children.len() as f32) < min_cell;
            if stack {
                let mut out = col().w_full().gap(gap_px.max(8.));
                for (idx, child) in children.iter().enumerate() {
                    out = out.child(render_node(ctx, child, &format!("{pos}.{idx}"), width));
                }
                out
            } else {
                let mut out = row().w_full().items_stretch().gap(gap_px);
                for (idx, child) in children.iter().enumerate() {
                    let w_share = child.base().weight.unwrap_or(1.0);
                    let child_w = (usable * (w_share / total_w.max(1e-6)) as f32).max(60.);
                    out = out.child(col().grow(w_share as f32).min_w(0.).child(render_node(
                        ctx,
                        child,
                        &format!("{pos}.{idx}"),
                        child_w,
                    )));
                }
                out
            }
        }
        UiNode::Grid {
            columns,
            gap,
            children,
            ..
        } => {
            let gap_px = (*gap as f32) * 8.;
            let cols = (*columns)
                .min(((width + gap_px) / 160.).floor().max(1.) as usize)
                .max(1);
            let col_w = ((width - gap_px * cols.saturating_sub(1) as f32) / cols as f32).max(80.);
            let mut grid = col().w_full().gap(gap_px);
            let mut current = row().w_full().items_start().gap(gap_px);
            let mut used = 0usize;
            for (idx, child) in children.iter().enumerate() {
                let span = child.base().span.unwrap_or(1).min(cols);
                if used > 0 && used + span > cols {
                    grid = grid.child(current);
                    current = row().w_full().items_start().gap(gap_px);
                    used = 0;
                }
                let cell_w = col_w * span as f32 + gap_px * span.saturating_sub(1) as f32;
                current = current.child(col().grow(span as f32).min_w(0.).child(render_node(
                    ctx,
                    child,
                    &format!("{pos}.{idx}"),
                    cell_w,
                )));
                used += span;
            }
            if used > 0 {
                if used < cols {
                    current = current.child(el().grow((cols - used) as f32).min_w(0.));
                }
                grid = grid.child(current);
            }
            grid
        }
        UiNode::Text { text: body, .. } => text(body)
            .font(type_::BODY)
            .color(t.ink_1)
            .w_full()
            .wrap()
            .selectable(true),
        UiNode::Caption { text: body, .. } => text(body)
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap()
            .selectable(true),
        UiNode::Image(img) => render_image(ctx, img, pos, width),
        UiNode::Blend {
            mode,
            opacity,
            a,
            b,
            caption,
            ..
        } => render_blend(ctx, *mode, *opacity, a, b, caption.as_deref(), pos, width),
        UiNode::ChartBar {
            stacked,
            title,
            unit,
            max,
            bars,
            ..
        } => {
            if *stacked {
                render_stacked_chart(ctx.theme, title.as_deref(), unit.as_deref(), *max, bars)
            } else {
                render_bar_chart(ctx.theme, title.as_deref(), unit.as_deref(), *max, bars)
            }
        }
        UiNode::ChartSeries {
            area,
            title,
            unit,
            min,
            max,
            labels,
            series,
            ..
        } => render_series_chart(
            ctx.theme,
            *area,
            title.as_deref(),
            unit.as_deref(),
            *min,
            *max,
            labels.as_deref(),
            series,
            width,
        ),
        UiNode::Progress {
            label,
            value,
            text: right,
            color,
            ..
        } => render_progress(ctx.theme, label, *value, right.as_deref(), *color),
        UiNode::KeyValue { title, rows, .. } => render_keyvalue(ctx.theme, title.as_deref(), rows),
        UiNode::Status { title, rows, .. } => render_status(ctx.theme, title.as_deref(), rows),
        UiNode::Metrics { title, items, .. } => {
            render_metrics(ctx.theme, title.as_deref(), items, width)
        }
        UiNode::Card {
            title,
            subtitle,
            badge,
            children,
            ..
        } => render_card(
            ctx,
            title.as_deref(),
            subtitle.as_deref(),
            badge.as_ref(),
            children,
            pos,
            width,
        ),
        UiNode::Callout {
            tone,
            title,
            text: body,
            ..
        } => render_callout(ctx.theme, *tone, title.as_deref(), body),
        UiNode::Tabs { active, items, .. } => render_tabs(ctx, *active, items, pos, width),
        UiNode::Collapse {
            title,
            summary,
            open,
            children,
            ..
        } => render_collapse(ctx, title, summary.as_deref(), *open, children, pos, width),
        UiNode::Timeline { title, items, .. } => {
            render_timeline(ctx.theme, title.as_deref(), items)
        }
        UiNode::Graph {
            title,
            direction,
            nodes,
            edges,
            ..
        } => render_graph(ctx.theme, title.as_deref(), *direction, nodes, edges, width),
        UiNode::Table {
            title,
            columns,
            rows,
            ..
        } => render_table(ctx, title.as_deref(), columns, rows, pos),
    }
}

fn render_badge_pill(badge: &UiBadge, t: Palette) -> El {
    let (glyph, ink) = state_visual(badge.state, t);
    row()
        .h(20.)
        .px(7.)
        .items_center()
        .gap(4.)
        .radius(radius::FULL)
        .fill(ink.alpha(0.14))
        .child(text(glyph).font(type_::MICRO).color(ink).nowrap())
        .child(text(&badge.label).font(type_::MICRO).color(ink).nowrap())
}

enum ImageLoad {
    Ready(RenderedPixels),
    Loading,
    Failed(String),
}

fn image_load_state(s: &State, img: &UiImage) -> ImageLoad {
    let source = Picture::Reply {
        thread: s.thread.source_id,
        path: img.src.clone(),
    };
    match s.source.server().image(&source) {
        None => ImageLoad::Loading,
        Some(Err(why)) => ImageLoad::Failed(why),
        Some(Ok(_)) => match processed_image_cached(s, img) {
            Some(rendered) => ImageLoad::Ready(rendered),
            None => ImageLoad::Failed(super::words::picture_unreadable().to_string()),
        },
    }
}

fn render_image_placeholder(
    theme: Theme,
    key: String,
    message: &str,
    retry_sources: Vec<Picture>,
) -> El {
    let t = theme.palette();
    let mut box_row = row()
        .w_full()
        .min_h(64.)
        .px(12.)
        .py(10.)
        .gap(10.)
        .center()
        .radius(radius::MD)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(
            text(message)
                .font(type_::SMALL)
                .color(t.ink_3)
                .wrap()
                .shrink(),
        );
    if !retry_sources.is_empty() {
        let retry_label = language::desktop("Retry", "Reintentar");
        box_row = box_row.child(
            controls::button(
                row().h(24.).px(10.).center().radius(radius::SM),
                &key,
                retry_label,
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .on_press(move |s: &mut State| {
                for src in &retry_sources {
                    s.source.server_mut().retry_image(src);
                }
            })
            .child(text(retry_label).font(type_::SMALL).color(t.ink_2)),
        );
    }
    box_row
}

fn render_image(ctx: &RenderCtx<'_>, img: &UiImage, pos: &str, width: f32) -> El {
    let t = ctx.theme.palette();
    let max_w = (width - 2.).max(80.);
    const MAX_H: f32 = 340.;
    let label = img
        .caption
        .as_deref()
        .filter(|c| !c.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| image_viewer::display_name(Path::new(&img.src)));
    let mut out = col().w_full().gap(4.);
    match image_load_state(ctx.s, img) {
        ImageLoad::Ready((_, pixels, orig_w, orig_h, _)) => {
            let scale = (max_w / orig_w.max(1) as f32)
                .min(MAX_H / orig_h.max(1) as f32)
                .min(1.);
            let draw_w = (orig_w as f32 * scale).max(60.);
            let draw_h = (orig_h as f32 * scale).max(40.);
            let set = ctx.viewer_set.to_vec();
            let open_idx = ctx.positions.get(pos).copied().unwrap_or(0);
            out = out.child(
                controls::button(
                    el().w(draw_w)
                        .h(draw_h)
                        .radius(radius::MD)
                        .border(1., t.line_1)
                        .clip_rounded(radius::MD),
                    &format!("ui-image-{}-{pos}", ctx.block_key),
                    &label,
                    t,
                )
                .radius(radius::MD)
                .on_press(move |s: &mut State| {
                    s.viewer = ImageViewer::open(set.clone(), open_idx);
                })
                .child(
                    el().w(draw_w)
                        .h(draw_h)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                ),
            );
        }
        ImageLoad::Loading => {
            out = out.child(render_image_placeholder(
                ctx.theme,
                format!("ui-image-retry-{}-{pos}", ctx.block_key),
                super::words::picture_loading(),
                Vec::new(),
            ));
        }
        ImageLoad::Failed(why) => {
            let retry_source = Picture::Reply {
                thread: ctx.s.thread.source_id,
                path: img.src.clone(),
            };
            out = out.child(render_image_placeholder(
                ctx.theme,
                format!("ui-image-retry-{}-{pos}", ctx.block_key),
                &why,
                vec![retry_source],
            ));
        }
    }
    if let Some(caption) = &img.caption
        && !caption.trim().is_empty()
    {
        out = out.child(text(caption).font(type_::SMALL).color(t.ink_3).wrap());
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_blend(
    ctx: &RenderCtx<'_>,
    mode: BlendMode,
    opacity: f64,
    a: &UiImage,
    b: &UiImage,
    caption: Option<&str>,
    pos: &str,
    width: f32,
) -> El {
    let t = ctx.theme.palette();
    let state_key = format!("{}:{pos}", ctx.block_key);
    let active = ctx
        .s
        .thread
        .ui
        .blend_override
        .get(&state_key)
        .copied()
        .unwrap_or_else(|| default_blend_view(mode));
    let split = ctx
        .s
        .thread
        .ui
        .wipe_split
        .get(&state_key)
        .copied()
        .unwrap_or(if mode == BlendMode::Wipe {
            (opacity as f32).clamp(0.05, 0.95)
        } else {
            0.5
        });

    let mut bar = row().w_full().items_center().gap(4.);
    for (view_kind, lbl) in [
        (BlendView::Wipe, "Wipe"),
        (BlendView::Overlay, "Overlay"),
        (BlendView::Difference, "Diff"),
        (BlendView::A, "A"),
        (BlendView::B, "B"),
    ] {
        let on = active == view_kind;
        let key_clone = state_key.clone();
        bar = bar.child(
            controls::button(
                row().h(22.).px(8.).center().radius(radius::FULL),
                &format!("ui-blend-{}-{pos}-{lbl}", ctx.block_key),
                lbl,
                t,
            )
            .radius(radius::FULL)
            .fill(if on {
                t.overlay_selected
            } else {
                t.overlay_hover
            })
            .on_press(move |s: &mut State| {
                s.thread
                    .ui
                    .blend_override
                    .insert(key_clone.clone(), view_kind);
            })
            .child(
                text(lbl)
                    .font(type_::MICRO)
                    .color(if on { t.ink_1 } else { t.ink_3 }),
            ),
        );
    }

    let set_open = ctx.viewer_set.to_vec();
    let open_idx = ctx.positions.get(pos).copied().unwrap_or(0);
    bar = bar.child(el().grow(1.)).child(
        controls::button(
            row().h(22.).px(8.).center().radius(radius::FULL),
            &format!("ui-blend-open-{}-{pos}", ctx.block_key),
            language::desktop("Open full screen", "Abrir a pantalla completa"),
            t,
        )
        .radius(radius::FULL)
        .fill(t.overlay_hover)
        .on_press(move |s: &mut State| {
            s.viewer = ImageViewer::open(set_open.clone(), open_idx);
        })
        .child(
            text(language::desktop("Expand", "Ampliar"))
                .font(type_::MICRO)
                .color(t.ink_2),
        ),
    );

    let max_w = (width - 2.).max(80.);
    const MAX_H: f32 = 340.;
    let mut out = col().w_full().gap(6.).child(bar);

    if active == BlendView::Wipe {
        if let (Some((_, pix_a, orig_w, orig_h, _)), Some((_, pix_b, _, _, _))) = (
            processed_image_cached(ctx.s, a),
            processed_image_cached(ctx.s, b),
        ) {
            let scale = (max_w / orig_w.max(1) as f32)
                .min(MAX_H / orig_h.max(1) as f32)
                .min(1.);
            let draw_w = (orig_w as f32 * scale).max(80.);
            let draw_h = (orig_h as f32 * scale).max(48.);
            let split_x = (draw_w * split.clamp(0.04, 0.96)).round();
            let before_tag = a
                .caption
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .unwrap_or_else(|| language::desktop("Before", "Antes"));
            let after_tag = b
                .caption
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .unwrap_or_else(|| language::desktop("After", "Después"));
            let drag_key = state_key.clone();
            let set_dbl = ctx.viewer_set.to_vec();
            let wipe_box = el()
                .key(format!("ui-wipe-{}-{pos}", ctx.block_key))
                .w(draw_w)
                .h(draw_h)
                .radius(radius::MD)
                .border(1., t.line_1)
                .clip_rounded(radius::MD)
                .on_drag(
                    move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| match drag.phase {
                        Phase::Down if drag.clicks >= 2 => {
                            s.viewer = ImageViewer::open(set_dbl.clone(), open_idx);
                        }
                        Phase::Down | Phase::Move => {
                            let frac = (drag.x / drag.w.max(1.)).clamp(0.04, 0.96);
                            s.thread.ui.wipe_split.insert(drag_key.clone(), frac);
                        }
                        Phase::Up => {}
                    },
                )
                // Image B on the right (base layer).
                .child(
                    el().absolute(0., 0.)
                        .size(draw_w, draw_h)
                        .pixels_fit(&pix_b, rune::SurfaceFit::Fit),
                )
                // Image A clipped to the left of `split_x`.
                .child(
                    el().absolute(0., 0.)
                        .size(split_x, draw_h)
                        .clip_rounded(0.)
                        .child(
                            el().absolute(0., 0.)
                                .size(draw_w, draw_h)
                                .pixels_fit(&pix_a, rune::SurfaceFit::Fit),
                        ),
                )
                // Crisp vertical wipe divider line.
                .child(
                    el().absolute((split_x - 1.).max(0.), 0.)
                        .size(2., draw_h)
                        .fill(Color::WHITE.alpha(0.9)),
                )
                // Centered grab handle.
                .child(
                    row()
                        .absolute(
                            (split_x - 12.).clamp(2., (draw_w - 26.).max(2.)),
                            (draw_h * 0.5 - 12.).max(2.),
                        )
                        .size(24., 24.)
                        .center()
                        .radius(radius::FULL)
                        .fill(Color::BLACK.alpha(0.72))
                        .border(1.5, Color::WHITE.alpha(0.9))
                        .child(text("↔").font(type_::MICRO).color(Color::WHITE).nowrap()),
                )
                // Corner labels.
                .child(
                    row()
                        .absolute(8., 8.)
                        .h(18.)
                        .px(6.)
                        .center()
                        .radius(radius::SM)
                        .fill(Color::BLACK.alpha(0.58))
                        .child(
                            text(before_tag)
                                .font(type_::MICRO)
                                .color(Color::WHITE)
                                .nowrap(),
                        ),
                )
                .child(
                    row()
                        .absolute((draw_w - 54.).max(64.), 8.)
                        .h(18.)
                        .px(6.)
                        .center()
                        .radius(radius::SM)
                        .fill(Color::BLACK.alpha(0.58))
                        .child(
                            text(after_tag)
                                .font(type_::MICRO)
                                .color(Color::WHITE)
                                .nowrap(),
                        ),
                );
            out = out.child(wipe_box);
        } else {
            let mut failed_msg = None;
            let mut retry_sources = Vec::new();
            for side in [a, b] {
                if let ImageLoad::Failed(why) = image_load_state(ctx.s, side) {
                    if failed_msg.is_none() {
                        failed_msg = Some(why);
                    }
                    retry_sources.push(Picture::Reply {
                        thread: ctx.s.thread.source_id,
                        path: side.src.clone(),
                    });
                }
            }
            out = out.child(render_image_placeholder(
                ctx.theme,
                format!("ui-blend-retry-{}-{pos}", ctx.block_key),
                failed_msg
                    .as_deref()
                    .unwrap_or_else(|| super::words::picture_loading()),
                retry_sources,
            ));
        }
    } else {
        let rendered = match active {
            BlendView::Overlay => processed_blend_cached(ctx.s, a, b, BlendMode::Overlay, opacity),
            BlendView::Difference => {
                processed_blend_cached(ctx.s, a, b, BlendMode::Difference, opacity)
            }
            BlendView::A => processed_image_cached(ctx.s, a),
            BlendView::B => processed_image_cached(ctx.s, b),
            BlendView::Wipe => unreachable!(),
        };
        if let Some((_, pixels, orig_w, orig_h, _)) = rendered {
            let scale = (max_w / orig_w.max(1) as f32)
                .min(MAX_H / orig_h.max(1) as f32)
                .min(1.);
            let draw_w = (orig_w as f32 * scale).max(60.);
            let draw_h = (orig_h as f32 * scale).max(40.);
            let set = ctx.viewer_set.to_vec();
            let label = caption.unwrap_or("Comparison").to_string();
            out = out.child(
                controls::button(
                    el().w(draw_w)
                        .h(draw_h)
                        .radius(radius::MD)
                        .border(1., t.line_1)
                        .clip_rounded(radius::MD),
                    &format!("ui-blend-img-{}-{pos}", ctx.block_key),
                    &label,
                    t,
                )
                .radius(radius::MD)
                .on_press(move |s: &mut State| {
                    s.viewer = ImageViewer::open(set.clone(), open_idx);
                })
                .child(
                    el().w(draw_w)
                        .h(draw_h)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                ),
            );
        } else {
            let sides: Vec<&UiImage> = match active {
                BlendView::A => vec![a],
                BlendView::B => vec![b],
                _ => vec![a, b],
            };
            let mut failed_msg = None;
            let mut retry_sources = Vec::new();
            for side in sides {
                if let ImageLoad::Failed(why) = image_load_state(ctx.s, side) {
                    if failed_msg.is_none() {
                        failed_msg = Some(why);
                    }
                    retry_sources.push(Picture::Reply {
                        thread: ctx.s.thread.source_id,
                        path: side.src.clone(),
                    });
                }
            }
            out = out.child(render_image_placeholder(
                ctx.theme,
                format!("ui-blend-retry-{}-{pos}", ctx.block_key),
                failed_msg
                    .as_deref()
                    .unwrap_or_else(|| super::words::picture_loading()),
                retry_sources,
            ));
        }
    }
    if let Some(caption) = caption
        && !caption.trim().is_empty()
    {
        out = out.child(text(caption).font(type_::SMALL).color(t.ink_3).wrap());
    }
    out
}

fn render_bar_chart(
    theme: Theme,
    title: Option<&str>,
    unit: Option<&str>,
    max: Option<f64>,
    bars: &[UiBar],
) -> El {
    let t = theme.palette();
    let scale = max
        .unwrap_or_else(|| bars.iter().map(|b| b.value).fold(0.0_f64, f64::max))
        .max(1e-9);
    let unit = unit.unwrap_or("");
    let mut card = col()
        .w_full()
        .padding(12.)
        .gap(8.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1));
    }
    for bar in bars {
        let frac = (bar.value / scale).clamp(0.0, 1.0) as f32;
        let fill = color_of(bar.color, t);
        let value_str = format!("{}{unit}", format_value(bar.value));
        card = card.child(
            row()
                .w_full()
                .items_center()
                .gap(10.)
                .child(
                    text(&bar.label)
                        .font(type_::SMALL)
                        .color(t.ink_2)
                        .w(120.)
                        .truncate(),
                )
                .child(
                    row()
                        .grow(1.)
                        .min_w(40.)
                        .h(8.)
                        .radius(radius::FULL)
                        .fill(t.overlay_pressed)
                        .clip_rounded(radius::FULL)
                        .children((frac > 0.0).then(|| {
                            el().h(8.)
                                .grow(frac.max(0.02))
                                .radius(radius::FULL)
                                .fill(fill)
                        }))
                        .children((frac < 1.0).then(|| el().h(8.).grow((1.0 - frac).max(0.0)))),
                )
                .child(
                    text(value_str)
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_1)
                        .w(64.)
                        .align(rune::Align::End)
                        .nowrap(),
                ),
        );
    }
    card
}

fn render_stacked_chart(
    theme: Theme,
    title: Option<&str>,
    unit: Option<&str>,
    max: Option<f64>,
    bars: &[UiBar],
) -> El {
    let t = theme.palette();
    let total: f64 = bars.iter().map(|b| b.value).sum();
    let denom = max.unwrap_or(total).max(total).max(1e-9);
    let unit = unit.unwrap_or("");
    let mut card = col()
        .w_full()
        .grow(1.)
        .padding(12.)
        .gap(10.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .child(
                    text(title)
                        .font(type_::SECTION)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(
                    text(format!("{}{unit}", format_value(total)))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_3)
                        .nowrap(),
                ),
        );
    }
    let mut track = row()
        .w_full()
        .h(12.)
        .gap(2.)
        .radius(radius::FULL)
        .fill(t.overlay_pressed)
        .clip_rounded(radius::FULL);
    for (idx, bar) in bars.iter().enumerate() {
        if bar.value <= 0.0 {
            continue;
        }
        let color = color_of(
            bar.color
                .or(Some(SERIES_PALETTE[idx % SERIES_PALETTE.len()])),
            t,
        );
        let frac = (bar.value / denom).clamp(0.0, 1.0) as f32;
        track = track.child(el().h(12.).grow(frac.max(0.015)).fill(color));
    }
    let spare = ((denom - total) / denom).clamp(0.0, 1.0) as f32;
    if spare > 0.005 {
        track = track.child(el().h(12.).grow(spare));
    }
    card = card.child(track);

    let mut legend = col().w_full().gap(5.);
    for (idx, bar) in bars.iter().enumerate() {
        let color = color_of(
            bar.color
                .or(Some(SERIES_PALETTE[idx % SERIES_PALETTE.len()])),
            t,
        );
        let pct = if total > 0.0 {
            ((bar.value / total) * 100.0).round() as i32
        } else {
            0
        };
        legend = legend.child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .child(el().size(8., 8.).radius(radius::FULL).fill(color))
                .child(
                    text(&bar.label)
                        .font(type_::SMALL)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(
                    text(format!("{}{unit}", format_value(bar.value)))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_1)
                        .nowrap(),
                )
                .child(
                    text(format!("{pct}%"))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3)
                        .w(36.)
                        .align(rune::Align::End)
                        .nowrap(),
                ),
        );
    }
    card.child(legend)
}

#[allow(clippy::too_many_arguments)]
fn render_series_chart(
    theme: Theme,
    area: bool,
    title: Option<&str>,
    unit: Option<&str>,
    min: Option<f64>,
    max: Option<f64>,
    labels: Option<&[String]>,
    series: &[UiSeries],
    width: f32,
) -> El {
    let t = theme.palette();
    let unit = unit.unwrap_or("");
    let lo = min.unwrap_or_else(|| {
        series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .fold(f64::INFINITY, f64::min)
    });
    let hi = max.unwrap_or_else(|| {
        series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .fold(f64::NEG_INFINITY, f64::max)
    });
    let (lo, hi) = if (hi - lo).abs() < 1e-9 {
        (lo - 1.0, hi + 1.0)
    } else {
        (lo, hi)
    };
    let span = hi - lo;
    let mid = (lo + hi) * 0.5;

    let y_hi = format!("{}{unit}", format_axis_value(hi, span));
    let y_mid = format!("{}{unit}", format_axis_value(mid, span));
    let y_lo = format!("{}{unit}", format_axis_value(lo, span));
    let y_chars = y_hi.len().max(y_mid.len()).max(y_lo.len());
    let y_axis_w = ((y_chars as f32) * 6.8 + 8.).clamp(48., 78.);

    let plot_w = (width - y_axis_w - 36.).clamp(140., 760.);
    let plot_h = 152.0_f32;
    let rgb_series: Vec<([u8; 3], &[f64])> = series
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let c = color_of(
                s.color.or(Some(SERIES_PALETTE[idx % SERIES_PALETTE.len()])),
                t,
            );
            (color_to_rgb(c), s.values.as_slice())
        })
        .collect();
    let grid_rgb = color_to_rgb(t.ink_3);
    let pixels = cached_series_pixels(
        (plot_w * 2.0).round() as u32,
        (plot_h * 2.0).round() as u32,
        &rgb_series,
        area,
        lo,
        hi,
        grid_rgb,
    );

    let mut card = col()
        .w_full()
        .grow(1.)
        .padding(12.)
        .gap(8.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);

    if let Some(title) = title {
        card = card.child(
            text(title)
                .font(type_::SECTION)
                .color(t.ink_1)
                .w_full()
                .wrap(),
        );
    }
    let mut legend = row().w_full().flex_wrap().items_center().gap(12.);
    for (idx, s) in series.iter().enumerate() {
        let c = color_of(
            s.color.or(Some(SERIES_PALETTE[idx % SERIES_PALETTE.len()])),
            t,
        );
        let last = s.values.last().copied().unwrap_or(0.0);
        legend = legend.child(
            row()
                .items_center()
                .gap(5.)
                .child(el().size(7., 7.).radius(radius::FULL).fill(c))
                .child(text(&s.label).font(type_::MICRO).color(t.ink_2).nowrap())
                .child(
                    text(format!("{}{unit}", format_value(last)))
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_1)
                        .nowrap(),
                ),
        );
    }
    card = card.child(legend);

    let y_axis = col()
        .w(y_axis_w)
        .h(plot_h)
        .justify_between()
        .items_end()
        .py(4.)
        .child(
            text(y_hi)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3)
                .nowrap(),
        )
        .child(
            text(y_mid)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3)
                .nowrap(),
        )
        .child(
            text(y_lo)
                .font(type_::MICRO.features("'tnum' 1"))
                .color(t.ink_3)
                .nowrap(),
        );

    card = card.child(
        row().w_full().items_start().gap(8.).child(y_axis).child(
            el().grow(1.)
                .min_w(0.)
                .h(plot_h)
                .radius(radius::MD)
                .fill(t.surface_sunk.alpha(0.5))
                .border(1., t.line_1)
                .clip_rounded(radius::MD)
                .child(
                    el().w_full()
                        .h(plot_h)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                ),
        ),
    );

    if let Some(labels) = labels
        && !labels.is_empty()
    {
        let mut x_row = row()
            .w_full()
            .pl(y_axis_w + 8.)
            .items_center()
            .justify_between();
        x_row = x_row.child(text(&labels[0]).font(type_::MICRO).color(t.ink_3).nowrap());
        if labels.len() >= 3 {
            x_row = x_row.child(
                text(&labels[labels.len() / 2])
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .nowrap(),
            );
        }
        if labels.len() >= 2 {
            x_row = x_row.child(
                text(labels.last().unwrap())
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .nowrap(),
            );
        }
        card = card.child(x_row);
    }

    card
}

fn render_progress(
    theme: Theme,
    label: &str,
    value: f64,
    right: Option<&str>,
    color: Option<UiColor>,
) -> El {
    let t = theme.palette();
    let frac = value.clamp(0.0, 1.0) as f32;
    let pct = format!("{}%", (frac * 100.0).round() as i32);
    let summary = match right {
        Some(extra) if !extra.is_empty() => format!("{pct} · {extra}"),
        _ => pct,
    };
    let fill = color_of(color, t);
    col()
        .w_full()
        .padding(12.)
        .gap(6.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .child(
                    text(label)
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(
                    text(summary)
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_2)
                        .nowrap(),
                ),
        )
        .child(
            row()
                .w_full()
                .h(7.)
                .radius(radius::FULL)
                .fill(t.overlay_pressed)
                .clip_rounded(radius::FULL)
                .children((frac > 0.0).then(|| {
                    el().h(7.)
                        .grow(frac.max(0.02))
                        .radius(radius::FULL)
                        .fill(fill)
                }))
                .children((frac < 1.0).then(|| el().h(7.).grow((1.0 - frac).max(0.0)))),
        )
}

fn render_keyvalue(theme: Theme, title: Option<&str>, rows: &[UiKeyValueRow]) -> El {
    let t = theme.palette();
    let max_key_chars = rows
        .iter()
        .map(|r| r.key.chars().count())
        .max()
        .unwrap_or(8);
    let key_w = ((max_key_chars as f32) * 7.4 + 14.).clamp(112., 240.);
    let mono_keys = rows
        .iter()
        .any(|r| r.key.contains('.') || r.key.contains('_'));
    let mut card = col()
        .w_full()
        .padding(12.)
        .gap(0.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1).pb(6.));
    }
    for (idx, item) in rows.iter().enumerate() {
        let mut line = row().w_full().items_start().gap(14.).py(5.);
        if idx > 0 {
            line = line.border_sides([1., 0., 0., 0.], t.line_1);
        }
        card = card.child(
            line.child(
                text(&item.key)
                    .font(if mono_keys {
                        type_::CODE_UI
                    } else {
                        type_::SMALL
                    })
                    .color(t.ink_3)
                    .w(key_w)
                    .min_w(key_w)
                    .truncate(),
            )
            .child(
                text(&item.value)
                    .font(type_::UI)
                    .color(t.ink_1)
                    .grow(1.)
                    .min_w(0.)
                    .wrap()
                    .selectable(true),
            ),
        );
    }
    card
}

fn render_status(theme: Theme, title: Option<&str>, rows: &[UiStatusRow]) -> El {
    let t = theme.palette();
    let mut card = col()
        .w_full()
        .padding(12.)
        .gap(6.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1).pb(2.));
    }
    for item in rows {
        let (glyph, ink) = state_visual(item.state, t);
        let mut line = row()
            .w_full()
            .items_start()
            .gap(8.)
            .child(text(glyph).font(type_::UI).color(ink).w(14.))
            .child(
                text(&item.label)
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .shrink()
                    .nowrap(),
            );
        if let Some(note) = &item.note {
            line = line.child(
                text(note)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
        }
        card = card.child(line);
    }
    card
}

fn render_metrics(theme: Theme, title: Option<&str>, items: &[UiMetric], width: f32) -> El {
    let t = theme.palette();
    let cols = ((width / 155.).floor() as usize)
        .clamp(1, 4)
        .min(items.len().max(1));
    let mut wrap = col().w_full().gap(8.);
    if let Some(title) = title {
        wrap = wrap.child(text(title).font(type_::SECTION).color(t.ink_1));
    }
    for chunk in items.chunks(cols) {
        let mut line = row().w_full().items_stretch().gap(8.);
        for item in chunk {
            let tone = color_of(item.tone, t);
            let mut tile = col()
                .grow(1.)
                .min_w(0.)
                .padding(12.)
                .gap(6.)
                .radius(radius::LG)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(
                    text(&item.label)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .truncate(),
                );
            let val_style = rune::TextStyle::new(18., 600.).lh(24.).features("'tnum' 1");
            let mut val_row = row()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap(6.)
                .child(text(&item.value).font(val_style).color(t.ink_1).nowrap());
            if let Some(delta) = &item.delta {
                val_row = val_row.child(
                    row()
                        .h(20.)
                        .px(6.)
                        .center()
                        .radius(radius::FULL)
                        .fill(tone.alpha(0.14))
                        .child(
                            text(delta)
                                .font(type_::MICRO.features("'tnum' 1"))
                                .color(tone)
                                .nowrap(),
                        ),
                );
            }
            tile = tile.child(val_row);
            if let Some(spark) = &item.spark {
                let card_w = ((width - cols.saturating_sub(1) as f32 * 8.) / cols as f32 - 24.)
                    .clamp(80., 360.);
                let pixels = cached_spark_pixels(
                    (card_w * 2.0).round() as u32,
                    52,
                    spark,
                    color_to_rgb(tone),
                );
                tile = tile.child(
                    el().w_full()
                        .h(26.)
                        .pixels_fit(&pixels, rune::SurfaceFit::Fit),
                );
            }
            line = line.child(tile);
        }
        if chunk.len() < cols {
            line = line.child(el().grow((cols - chunk.len()) as f32).min_w(0.));
        }
        wrap = wrap.child(line);
    }
    wrap
}

fn render_card(
    ctx: &RenderCtx<'_>,
    title: Option<&str>,
    subtitle: Option<&str>,
    badge: Option<&UiBadge>,
    children: &[UiNode],
    pos: &str,
    width: f32,
) -> El {
    let t = ctx.theme.palette();
    let mut card = col()
        .w_full()
        .padding(14.)
        .gap(10.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if title.is_some() || badge.is_some() || subtitle.is_some() {
        let mut head_col = col().w_full().gap(2.);
        if title.is_some() || badge.is_some() {
            let mut top = row().w_full().items_center().gap(8.);
            if let Some(title) = title {
                top = top.child(
                    text(title)
                        .font(type_::TITLE)
                        .color(t.ink_1)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                );
            } else {
                top = top.child(el().grow(1.));
            }
            if let Some(badge) = badge {
                top = top.child(render_badge_pill(badge, t));
            }
            head_col = head_col.child(top);
        }
        if let Some(subtitle) = subtitle {
            head_col = head_col.child(text(subtitle).font(type_::SMALL).color(t.ink_3).wrap());
        }
        card = card.child(head_col);
    }
    let inner_w = (width - 28.).max(120.);
    for (idx, child) in children.iter().enumerate() {
        card = card.child(render_node(ctx, child, &format!("{pos}.{idx}"), inner_w));
    }
    card
}

fn render_callout(theme: Theme, tone: UiCalloutTone, title: Option<&str>, body: &str) -> El {
    let t = theme.palette();
    let (glyph, accent) = callout_visual(tone, t);
    let mut content = col().grow(1.).min_w(0.).gap(3.);
    if let Some(title) = title {
        content = content.child(text(title).font(type_::UI_MEDIUM).color(t.ink_1).wrap());
    }
    content = content.child(
        text(body)
            .font(type_::SMALL)
            .color(t.ink_2)
            .w_full()
            .wrap()
            .selectable(true),
    );
    row()
        .w_full()
        .items_start()
        .gap(10.)
        .padding(12.)
        .radius(radius::LG)
        .fill(accent.alpha(0.08))
        .border(1., accent.alpha(0.24))
        .border_sides([0., 0., 0., 3.], accent)
        .child(text(glyph).font(type_::UI_MEDIUM).color(accent).w(16.))
        .child(content)
}

fn render_tabs(
    ctx: &RenderCtx<'_>,
    initial: usize,
    items: &[UiTabItem],
    pos: &str,
    width: f32,
) -> El {
    let t = ctx.theme.palette();
    let state_key = format!("{}:{pos}", ctx.block_key);
    let active = ctx
        .s
        .thread
        .ui
        .active_tab
        .get(&state_key)
        .copied()
        .unwrap_or(initial)
        .min(items.len().saturating_sub(1));

    let mut strip = row()
        .w_full()
        .items_center()
        .gap(4.)
        .padding(3.)
        .radius(radius::MD)
        .fill(t.surface_sunk)
        .border(1., t.line_1);
    for (idx, item) in items.iter().enumerate() {
        let on = idx == active;
        let key_clone = state_key.clone();
        let mut tab_btn = controls::button(
            row().h(26.).px(10.).center().radius(radius::SM),
            &format!("ui-tab-{}-{pos}-{idx}", ctx.block_key),
            &item.label,
            t,
        )
        .radius(radius::SM)
        .on_press(move |s: &mut State| {
            s.thread.ui.active_tab.insert(key_clone.clone(), idx);
        })
        .child(
            text(&item.label)
                .font(if on {
                    rune::tok::TextStyle {
                        weight: 500.,
                        ..type_::SMALL
                    }
                } else {
                    type_::SMALL
                })
                .color(if on { t.ink_1 } else { t.ink_3 })
                .nowrap(),
        );
        if on {
            tab_btn = tab_btn.fill(t.surface_raised).border(1., t.line_1);
        }
        strip = strip.child(tab_btn);
    }

    let mut out = col().w_full().grow(1.).gap(8.).child(strip);
    if let Some(current) = items.get(active) {
        out = out.child(
            col()
                .w_full()
                .grow(1.)
                .fold_glide(rune::Spring::new(0.22, 0.0))
                .child(render_node(
                    ctx,
                    &current.content,
                    &format!("{pos}.t{active}"),
                    width,
                )),
        );
    }
    out
}

fn render_collapse(
    ctx: &RenderCtx<'_>,
    title: &str,
    summary: Option<&str>,
    initial_open: bool,
    children: &[UiNode],
    pos: &str,
    width: f32,
) -> El {
    let t = ctx.theme.palette();
    let state_key = format!("{}:{pos}", ctx.block_key);
    let open = ctx
        .s
        .thread
        .ui
        .collapse_open
        .get(&state_key)
        .copied()
        .unwrap_or(initial_open);

    let key_clone = state_key.clone();
    let mut header = controls::button(
        row().w_full().items_center().gap(8.).px(12.).py(10.),
        &format!("ui-collapse-{}-{pos}", ctx.block_key),
        title,
        t,
    )
    .radius(radius::LG)
    .on_press(move |s: &mut State| {
        let now = s
            .thread
            .ui
            .collapse_open
            .get(&key_clone)
            .copied()
            .unwrap_or(initial_open);
        s.thread.ui.collapse_open.insert(key_clone.clone(), !now);
    })
    .child(icon(if open { &icons::DOWN } else { &icons::RIGHT }, 12.).color(t.ink_3))
    .child(
        text(title)
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .truncate(),
    );
    if let Some(summary) = summary {
        header = header.child(text(summary).font(type_::SMALL).color(t.ink_3).nowrap());
    }

    let mut card = col()
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .fold_glide(rune::Spring::new(0.22, 0.0))
        .child(header);
    if open {
        let mut body = col()
            .w_full()
            .px(12.)
            .pb(12.)
            .pt(8.)
            .gap(8.)
            .border_sides([1., 0., 0., 0.], t.line_1);
        let inner_w = (width - 24.).max(120.);
        for (idx, child) in children.iter().enumerate() {
            body = body.child(render_node(ctx, child, &format!("{pos}.{idx}"), inner_w));
        }
        card = card.child(body);
    }
    card
}

fn render_timeline(theme: Theme, title: Option<&str>, items: &[UiTimelineItem]) -> El {
    let t = theme.palette();
    let mut card = col()
        .w_full()
        .grow(1.)
        .padding(12.)
        .gap(0.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1).pb(8.));
    }
    for (idx, item) in items.iter().enumerate() {
        let last = idx + 1 == items.len();
        let (glyph, ink) = state_visual(item.state, t);
        let mut rail = col().w(18.).items_center().child(
            row()
                .size(18., 18.)
                .center()
                .radius(radius::FULL)
                .fill(ink.alpha(0.15))
                .child(text(glyph).font(type_::MICRO).color(ink).nowrap()),
        );
        if !last {
            rail = rail.child(el().w(1.5).grow(1.).min_h(16.).fill(t.line_2));
        }
        let mut head = row().w_full().items_center().gap(8.).child(
            text(&item.label)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        );
        if let Some(time) = &item.time {
            head = head.child(
                text(time)
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_3)
                    .nowrap(),
            );
        }
        let mut content = col()
            .grow(1.)
            .min_w(0.)
            .pb(if last { 0. } else { 12. })
            .gap(2.)
            .child(head);
        if let Some(detail) = &item.detail {
            content = content.child(
                text(detail)
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .w_full()
                    .wrap()
                    .selectable(true),
            );
        }
        card = card.child(
            row()
                .w_full()
                .items_stretch()
                .gap(10.)
                .child(rail)
                .child(content),
        );
    }
    card
}

fn render_graph(
    theme: Theme,
    title: Option<&str>,
    direction: GraphDirection,
    nodes: &[UiGraphNode],
    edges: &[UiGraphEdge],
    width: f32,
) -> El {
    let t = theme.palette();
    let layers = graph_layers(nodes, edges);
    let by_id: HashMap<&str, &UiGraphNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let layer_of: HashMap<&str, usize> = layers
        .iter()
        .enumerate()
        .flat_map(|(l_idx, layer)| {
            layer
                .iter()
                .map(move |&n_idx| (nodes[n_idx].id.as_str(), l_idx))
        })
        .collect();
    let simple_chain = layers.iter().all(|l| l.len() == 1);
    let horizontal = direction == GraphDirection::Lr
        && layers.len() <= 5
        && width >= if simple_chain { 520. } else { 420. };

    let mut card = col()
        .w_full()
        .grow(1.)
        .padding(12.)
        .gap(10.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1));
    }

    let single_row_chain = layers.iter().all(|l| l.len() == 1);
    let render_node_box = |n: &UiGraphNode, stretch: bool| -> El {
        let accent = color_of(n.tone, t);
        let mut box_el = col()
            .min_w(0.)
            .px(10.)
            .py(8.)
            .gap(2.)
            .justify_center()
            .radius(radius::MD)
            .fill(t.surface_raised_2)
            .border(1., t.line_2)
            .border_sides([0., 0., 0., 3.], accent);
        if stretch {
            box_el = box_el.grow(1.);
        }
        if let Some(group) = &n.group {
            box_el = box_el.child(text(group).font(type_::MICRO).color(t.ink_3).truncate());
        }
        box_el.child(text(&n.label).font(type_::UI_MEDIUM).color(t.ink_1).wrap())
    };

    // Track which edges are rendered directly inline between adjacent layers so
    // we never repeat them redundantly in a second table underneath.
    let mut inline_edges: Vec<usize> = Vec::new();
    let between_label =
        |from_layer: usize, to_layer: usize, inline_edges: &mut Vec<usize>| -> Option<String> {
            let matching: Vec<(usize, &UiGraphEdge)> = edges
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    layer_of.get(e.from.as_str()) == Some(&from_layer)
                        && layer_of.get(e.to.as_str()) == Some(&to_layer)
                })
                .collect();
            if matching.len() == 1 && layers[from_layer].len() == 1 && layers[to_layer].len() == 1 {
                inline_edges.push(matching[0].0);
                matching[0].1.label.clone()
            } else {
                None
            }
        };

    if horizontal {
        let mut flow = row().w_full().items_stretch().gap(6.);
        for (l_idx, layer) in layers.iter().enumerate() {
            let mut column = col().w(0.).grow(1.).min_w(0.).justify_center().gap(6.);
            for &n_idx in layer {
                column = column.child(render_node_box(&nodes[n_idx], single_row_chain));
            }
            flow = flow.child(column);
            if l_idx + 1 < layers.len() {
                let lbl = between_label(l_idx, l_idx + 1, &mut inline_edges);
                let mut connector = col().justify_center().items_center().gap(2.).px(2.);
                if let Some(lbl) = lbl {
                    connector = connector.child(
                        row()
                            .h(18.)
                            .px(6.)
                            .center()
                            .radius(radius::FULL)
                            .fill(t.overlay_hover)
                            .border(1., t.line_1)
                            .child(
                                text(lbl)
                                    .font(type_::MICRO.features("'tnum' 1"))
                                    .color(t.ink_2)
                                    .nowrap(),
                            ),
                    );
                }
                connector = connector.child(
                    row()
                        .items_center()
                        .gap(1.)
                        .child(el().w(14.).h(1.5).fill(t.line_2))
                        .child(text("→").font(type_::MICRO).color(t.ink_3).nowrap()),
                );
                flow = flow.child(connector);
            }
        }
        card = card.child(flow);
    } else {
        let mut flow = col().w_full().gap(4.);
        for (l_idx, layer) in layers.iter().enumerate() {
            let mut line = row().w_full().items_stretch().gap(8.);
            for &n_idx in layer {
                line = line.child(
                    col()
                        .w(0.)
                        .grow(1.)
                        .min_w(0.)
                        .child(render_node_box(&nodes[n_idx], true)),
                );
            }
            flow = flow.child(line);
            if l_idx + 1 < layers.len() {
                let lbl = between_label(l_idx, l_idx + 1, &mut inline_edges);
                let mut step = row().w_full().pl(16.).items_center().gap(8.).py(2.);
                step = step.child(text("↓").font(type_::UI_MEDIUM).color(t.ink_3).nowrap());
                if let Some(lbl) = lbl {
                    step = step.child(
                        row()
                            .h(18.)
                            .px(6.)
                            .center()
                            .radius(radius::FULL)
                            .fill(t.overlay_hover)
                            .border(1., t.line_1)
                            .child(
                                text(lbl)
                                    .font(type_::MICRO.features("'tnum' 1"))
                                    .color(t.ink_2)
                                    .nowrap(),
                            ),
                    );
                }
                flow = flow.child(step);
            }
        }
        card = card.child(flow);
    }

    let remaining: Vec<&UiGraphEdge> = edges
        .iter()
        .enumerate()
        .filter(|(idx, _)| !inline_edges.contains(idx))
        .map(|(_, e)| e)
        .collect();
    if !remaining.is_empty() {
        let mut edge_list = col()
            .w_full()
            .pt(6.)
            .gap(4.)
            .border_sides([1., 0., 0., 0.], t.line_1);
        for e in remaining {
            let from_lbl = by_id
                .get(e.from.as_str())
                .map_or(e.from.as_str(), |n| n.label.as_str());
            let to_lbl = by_id
                .get(e.to.as_str())
                .map_or(e.to.as_str(), |n| n.label.as_str());
            let mut line = row().w_full().items_center().gap(6.).child(
                text(from_lbl)
                    .font(type_::SMALL)
                    .color(t.ink_1)
                    .shrink()
                    .truncate(),
            );
            if let Some(lbl) = &e.label {
                line = line
                    .child(text("—").font(type_::MICRO).color(t.ink_3).nowrap())
                    .child(
                        row()
                            .h(18.)
                            .px(6.)
                            .center()
                            .radius(radius::FULL)
                            .fill(t.overlay_hover)
                            .child(text(lbl).font(type_::MICRO).color(t.ink_2).nowrap()),
                    )
                    .child(text("→").font(type_::MICRO).color(t.ink_3).nowrap());
            } else {
                line = line.child(text("→").font(type_::MICRO).color(t.ink_3).nowrap());
            }
            line = line.child(
                text(to_lbl)
                    .font(type_::SMALL)
                    .color(t.ink_1)
                    .shrink()
                    .truncate(),
            );
            edge_list = edge_list.child(line);
        }
        card = card.child(edge_list);
    }

    card
}

fn compare_cells(a: Option<&UiTableCell>, b: Option<&UiTableCell>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(UiTableCell::Number(x)), Some(UiTableCell::Number(y))) => {
            x.partial_cmp(y).unwrap_or(Ordering::Equal)
        }
        (Some(a), Some(b)) => {
            let sa = cell_sort_text(a);
            let sb = cell_sort_text(b);
            sa.to_lowercase().cmp(&sb.to_lowercase())
        }
    }
}

fn cell_sort_text(cell: &UiTableCell) -> String {
    match cell {
        UiTableCell::Text(s) => s.clone(),
        UiTableCell::Number(n) => format_value(*n),
        UiTableCell::Badge(b) => b.label.clone(),
    }
}

fn render_table(
    ctx: &RenderCtx<'_>,
    title: Option<&str>,
    columns: &[UiTableColumn],
    rows: &[HashMap<String, UiTableCell>],
    pos: &str,
) -> El {
    let t = ctx.theme.palette();
    let state_key = format!("{}:{pos}", ctx.block_key);
    let active_sort = ctx.s.thread.ui.table_sort.get(&state_key).copied();

    let mut max_by_col: HashMap<&str, f64> = HashMap::new();
    for col in columns {
        if !col.bar {
            continue;
        }
        let hi = rows
            .iter()
            .filter_map(|r| match r.get(&col.key) {
                Some(UiTableCell::Number(n)) => Some(*n),
                _ => None,
            })
            .fold(0.0_f64, f64::max);
        max_by_col.insert(col.key.as_str(), hi);
    }

    let mut order: Vec<usize> = (0..rows.len()).collect();
    if let Some((col_idx, asc)) = active_sort
        && let Some(sort_col) = columns.get(col_idx)
    {
        order.sort_by(|&i, &j| {
            let ord = compare_cells(rows[i].get(&sort_col.key), rows[j].get(&sort_col.key));
            if asc { ord } else { ord.reverse() }
        });
    }

    let mut card = col()
        .w_full()
        .grow(1.)
        .padding(12.)
        .gap(4.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    if let Some(title) = title {
        card = card.child(text(title).font(type_::SECTION).color(t.ink_1).pb(4.));
    }

    let col_weights: Vec<f32> = columns
        .iter()
        .map(|c| {
            if c.bar {
                1.4
            } else if !rows.is_empty()
                && rows
                    .iter()
                    .all(|r| matches!(r.get(&c.key), Some(UiTableCell::Badge(_)) | None))
            {
                0.75
            } else {
                1.0
            }
        })
        .collect();

    // Sortable header row.
    let mut header = row()
        .w_full()
        .items_center()
        .gap(10.)
        .pb(6.)
        .border_sides([0., 0., 1., 0.], t.line_1);
    for (col_idx, c) in columns.iter().enumerate() {
        let weight = col_weights[col_idx];
        let sort_mark = match active_sort {
            Some((idx, true)) if idx == col_idx => " ↑",
            Some((idx, false)) if idx == col_idx => " ↓",
            _ => "",
        };
        let label = format!("{}{sort_mark}", c.label);
        let key_clone = state_key.clone();
        let align_right = c.align == TableAlign::Right;
        let btn_inner = if align_right {
            row().justify_end().items_center()
        } else {
            row().items_center()
        };
        header = header.child(
            controls::button(
                btn_inner.w(0.).grow(weight).min_w(0.).py(4.),
                &format!("ui-table-sort-{}-{pos}-{col_idx}", ctx.block_key),
                &c.label,
                t,
            )
            .radius(radius::XS)
            .on_press(move |s: &mut State| {
                let next = match s.thread.ui.table_sort.get(&key_clone).copied() {
                    Some((idx, true)) if idx == col_idx => (col_idx, false),
                    _ => (col_idx, true),
                };
                s.thread.ui.table_sort.insert(key_clone.clone(), next);
            })
            .child(
                text(label)
                    .font(type_::MICRO)
                    .color(if sort_mark.is_empty() {
                        t.ink_3
                    } else {
                        t.ink_1
                    })
                    .truncate(),
            ),
        );
    }
    card = card.child(header);

    for (display_idx, &row_idx) in order.iter().enumerate() {
        let data_row = &rows[row_idx];
        let mut line = row().w_full().items_center().gap(10.).py(5.);
        if display_idx > 0 {
            line = line.border_sides([1., 0., 0., 0.], t.line_1);
        }
        for (col_idx, c) in columns.iter().enumerate() {
            let weight = col_weights[col_idx];
            let align_right = c.align == TableAlign::Right;
            let cell_el = match data_row.get(&c.key) {
                None => el().w(0.).grow(weight).min_w(0.),
                Some(UiTableCell::Text(s)) => text(s)
                    .font(type_::SMALL)
                    .color(t.ink_1)
                    .w(0.)
                    .grow(weight)
                    .min_w(0.)
                    .align(if align_right {
                        rune::Align::End
                    } else {
                        rune::Align::Start
                    })
                    .wrap()
                    .selectable(true),
                Some(UiTableCell::Number(n)) => {
                    let val_str =
                        format!("{}{}", format_value(*n), c.unit.as_deref().unwrap_or(""));
                    if c.bar {
                        let hi = max_by_col.get(c.key.as_str()).copied().unwrap_or(0.0);
                        let frac = if hi > 0.0 {
                            (*n / hi).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                        row()
                            .w(0.)
                            .grow(weight)
                            .min_w(0.)
                            .items_center()
                            .gap(8.)
                            .child(
                                row()
                                    .w(0.)
                                    .grow(1.)
                                    .min_w(36.)
                                    .h(6.)
                                    .radius(radius::FULL)
                                    .fill(t.overlay_pressed)
                                    .clip_rounded(radius::FULL)
                                    .children((frac > 0.0).then(|| {
                                        el().h(6.)
                                            .grow(frac.max(0.05))
                                            .radius(radius::FULL)
                                            .fill(t.accent)
                                    }))
                                    .children(
                                        (frac < 1.0)
                                            .then(|| el().h(6.).grow((1.0 - frac).max(0.0))),
                                    ),
                            )
                            .child(
                                text(val_str)
                                    .font(type_::SMALL.features("'tnum' 1"))
                                    .color(t.ink_1)
                                    .w(54.)
                                    .align(rune::Align::End)
                                    .nowrap(),
                            )
                    } else {
                        text(val_str)
                            .font(type_::SMALL.features("'tnum' 1"))
                            .color(t.ink_1)
                            .w(0.)
                            .grow(weight)
                            .min_w(0.)
                            .align(if align_right {
                                rune::Align::End
                            } else {
                                rune::Align::Start
                            })
                            .nowrap()
                    }
                }
                Some(UiTableCell::Badge(b)) => {
                    let container = if align_right {
                        row().w(0.).grow(weight).min_w(0.).justify_end()
                    } else {
                        row().w(0.).grow(weight).min_w(0.)
                    };
                    container.child(render_badge_pill(b, t))
                }
            };
            line = line.child(cell_el);
        }
        card = card.child(line);
    }

    card
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_axis_value_rounds_large_scales_and_keeps_small_precision() {
        assert_eq!(format_axis_value(1840.0, 1783.0), "1,840");
        assert_eq!(format_axis_value(948.5, 1783.0), "949");
        assert_eq!(format_axis_value(57.0, 1783.0), "57");
        assert_eq!(format_axis_value(7.5, 7.4), "7.5");
        assert_eq!(format_axis_value(11.2, 7.4), "11.2");
        assert_eq!(format_axis_value(-1234.0, 2000.0), "-1,234");
    }
}
