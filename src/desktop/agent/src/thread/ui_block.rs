//! Native Rune renderer for `moxen-ui` blocks in the desktop transcript.
//!
//! Renders every node natively using theme palette tokens, crisp tabular
//! figures, rounded progress/bar tracks, interactive blend mode toggles, and
//! click-to-open integration with the unified full-screen image viewer.

use std::{
    cell::RefCell,
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    path::Path,
    sync::Arc,
};

use moxen_agent_data::{
    attachments::Picture,
    uiblock::{
        BlendMode, ProcessedImage, UiBar, UiBlock, UiColor, UiImage, UiKeyValueRow, UiNode, UiOp,
        UiState, UiStatusRow, apply_ops, blend_images,
    },
};
use moxen_ui::{
    Palette, Theme, controls,
    tokens::{radius, type_},
};
use rune::{Color, El, col, el, row, text};

use crate::{
    image_viewer::{self, ImageSource, ImageViewer, ViewedImage},
    state::State,
};

/// Per-thread interactive state for `moxen-ui` widgets (blend mode overrides,
/// tabs, disclosures, wipe positions, table sorting).
#[derive(Clone, Debug, Default)]
pub struct UiBlockState {
    pub blend_override: HashMap<String, BlendView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendView {
    Overlay,
    Difference,
    A,
    B,
}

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

fn state_visual(state: UiState, t: Palette) -> (&'static str, Color) {
    match state {
        UiState::Live => ("●", t.accent),
        UiState::Held => ("○", t.state_wait),
        UiState::Broken => ("!", t.state_fail),
        UiState::Next => ("☐", t.ink_3),
        UiState::Done => ("✓", t.diff_add),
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
    opacity: f64,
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
        opacity.to_bits(),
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
                let out = blend_images(&pa, &pb, mode, opacity)?;
                let png = out.to_png().map(Arc::new);
                let pixels = rune::Pixels::from_rgba(out.width, out.height, out.rgba);
                Some((pixels, out.width, out.height, png))
            })
            .clone()
    })?;
    Some((key, res.0, res.1, res.2, res.3))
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
        | UiNode::Grid { children, .. } => {
            for (idx, child) in children.iter().enumerate() {
                collect_viewer_set(s, block_key, child, &format!("{path}.{idx}"), out);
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
                .unwrap_or(match mode {
                    BlendMode::Overlay => BlendView::Overlay,
                    BlendMode::Difference => BlendView::Difference,
                });
            let label = caption
                .as_deref()
                .filter(|c| !c.trim().is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| match active {
                    BlendView::Overlay => "Overlay".to_string(),
                    BlendView::Difference => "Difference".to_string(),
                    BlendView::A => image_viewer::display_name(Path::new(&a.src)),
                    BlendView::B => image_viewer::display_name(Path::new(&b.src)),
                });
            let rendered = match active {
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
                let mut out = row().w_full().items_start().gap(gap_px);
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
            title,
            unit,
            max,
            bars,
            ..
        } => render_bar_chart(ctx.theme, title.as_deref(), unit.as_deref(), *max, bars),
        UiNode::Progress {
            label,
            value,
            text: right,
            color,
            ..
        } => render_progress(ctx.theme, label, *value, right.as_deref(), *color),
        UiNode::KeyValue { title, rows, .. } => render_keyvalue(ctx.theme, title.as_deref(), rows),
        UiNode::Status { title, rows, .. } => render_status(ctx.theme, title.as_deref(), rows),
    }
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
    match processed_image_cached(ctx.s, img) {
        Some((_, pixels, orig_w, orig_h, _)) => {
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
        None => {
            out = out.child(
                row()
                    .w_full()
                    .h(64.)
                    .center()
                    .radius(radius::MD)
                    .fill(t.surface_raised)
                    .border(1., t.line_1)
                    .child(
                        text(super::words::picture_loading())
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    ),
            );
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
        .unwrap_or(match mode {
            BlendMode::Overlay => BlendView::Overlay,
            BlendMode::Difference => BlendView::Difference,
        });
    let mut bar = row().w_full().items_center().gap(4.);
    for (view_kind, lbl) in [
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

    let rendered = match active {
        BlendView::Overlay => processed_blend_cached(ctx.s, a, b, BlendMode::Overlay, opacity),
        BlendView::Difference => {
            processed_blend_cached(ctx.s, a, b, BlendMode::Difference, opacity)
        }
        BlendView::A => processed_image_cached(ctx.s, a),
        BlendView::B => processed_image_cached(ctx.s, b),
    };
    let max_w = (width - 2.).max(80.);
    const MAX_H: f32 = 340.;
    let mut out = col().w_full().gap(6.).child(bar);
    if let Some((_, pixels, orig_w, orig_h, _)) = rendered {
        let scale = (max_w / orig_w.max(1) as f32)
            .min(MAX_H / orig_h.max(1) as f32)
            .min(1.);
        let draw_w = (orig_w as f32 * scale).max(60.);
        let draw_h = (orig_h as f32 * scale).max(40.);
        let set = ctx.viewer_set.to_vec();
        let open_idx = ctx.positions.get(pos).copied().unwrap_or(0);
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
        out = out.child(
            row()
                .w_full()
                .h(64.)
                .center()
                .radius(radius::MD)
                .fill(t.surface_raised)
                .border(1., t.line_1)
                .child(
                    text(super::words::picture_loading())
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
        );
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
                        .w(56.)
                        .align(rune::Align::End)
                        .nowrap(),
                ),
        );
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
        card = card.child(
            row()
                .w_full()
                .items_start()
                .gap(12.)
                .child(
                    text(&item.key)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w(128.)
                        .min_w(96.)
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
