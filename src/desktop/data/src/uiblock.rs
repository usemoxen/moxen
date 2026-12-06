//! Pure, total parser, image-operation pipeline, and vector chart/sparkline
//! rasterizers for `moxen-ui` blocks, matching `src/core/threads/uiblock.ts`
//! and `src/tui/model/imageops.ts`.

use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
};

use serde_json::Value;

use crate::attachments::Image;

pub const UI_BLOCK_LANGUAGE: &str = "moxen-ui";
pub const UI_BLOCK_VERSION: u64 = 1;

pub const MAX_BYTES: usize = 32_000;
pub const MAX_DEPTH: usize = 6;
pub const MAX_NODES: usize = 80;
pub const MAX_IMAGES: usize = 8;
pub const MAX_CHILDREN: usize = 12;
pub const MAX_COLUMNS: usize = 6;
pub const MAX_OPS: usize = 8;
pub const MAX_SHAPES: usize = 12;
pub const MAX_BARS: usize = 16;
pub const MAX_SERIES: usize = 6;
pub const MAX_POINTS: usize = 60;
pub const MAX_ROWS: usize = 30;
pub const MAX_TABLE_COLUMNS: usize = 8;
pub const MAX_TABS: usize = 8;
pub const MAX_METRICS: usize = 12;
pub const MAX_SPARK: usize = 32;
pub const MAX_GRAPH_NODES: usize = 20;
pub const MAX_GRAPH_EDGES: usize = 40;
pub const MAX_LABEL: usize = 160;
pub const MAX_TEXT: usize = 2_000;

/// Maximum pixels in a processed `moxen-ui` image (matching TUI `MAX_OUTPUT_PIXELS`).
pub const MAX_OUTPUT_PIXELS: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiColor {
    Red,
    Yellow,
    Green,
    Blue,
    White,
    Black,
}

impl UiColor {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "red" => Some(Self::Red),
            "yellow" => Some(Self::Yellow),
            "green" => Some(Self::Green),
            "blue" => Some(Self::Blue),
            "white" => Some(Self::White),
            "black" => Some(Self::Black),
            _ => None,
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [230, 57, 70],
            Self::Yellow => [250, 200, 30],
            Self::Green => [60, 190, 90],
            Self::Blue => [60, 140, 240],
            Self::White => [255, 255, 255],
            Self::Black => [0, 0, 0],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiState {
    Live,
    Held,
    Broken,
    Next,
    Done,
}

impl UiState {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "live" => Some(Self::Live),
            "held" => Some(Self::Held),
            "broken" => Some(Self::Broken),
            "next" => Some(Self::Next),
            "done" => Some(Self::Done),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiCalloutTone {
    Info,
    Warn,
    Danger,
    Success,
}

impl UiCalloutTone {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "info" => Some(Self::Info),
            "warn" => Some(Self::Warn),
            "danger" => Some(Self::Danger),
            "success" => Some(Self::Success),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiShape {
    Box {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: UiColor,
    },
    Highlight {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        color: UiColor,
    },
    Arrow {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        color: UiColor,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiOp {
    Crop { x: f64, y: f64, w: f64, h: f64 },
    Pad { aspect: f64 },
    Annotate { shapes: Vec<UiShape> },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UiBase {
    pub weight: Option<f64>,
    pub span: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiImage {
    pub base: UiBase,
    pub src: String,
    pub alt: String,
    pub caption: Option<String>,
    pub ops: Vec<UiOp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlendMode {
    Overlay,
    Difference,
    Wipe,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiBar {
    pub label: String,
    pub value: f64,
    pub color: Option<UiColor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSeries {
    pub label: String,
    pub values: Vec<f64>,
    pub color: Option<UiColor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiMetric {
    pub label: String,
    pub value: String,
    pub delta: Option<String>,
    pub tone: Option<UiColor>,
    pub spark: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiBadge {
    pub label: String,
    pub state: UiState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiTabItem {
    pub label: String,
    pub content: UiNode,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiTimelineItem {
    pub label: String,
    pub state: UiState,
    pub time: Option<String>,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphDirection {
    Lr,
    Tb,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiGraphNode {
    pub id: String,
    pub label: String,
    pub group: Option<String>,
    pub tone: Option<UiColor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiGraphEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableAlign {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiTableColumn {
    pub key: String,
    pub label: String,
    pub align: TableAlign,
    pub bar: bool,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiTableCell {
    Text(String),
    Number(f64),
    Badge(UiBadge),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiKeyValueRow {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiStatusRow {
    pub label: String,
    pub state: UiState,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiNode {
    Row {
        base: UiBase,
        gap: usize,
        children: Vec<UiNode>,
    },
    Column {
        base: UiBase,
        gap: usize,
        children: Vec<UiNode>,
    },
    Grid {
        base: UiBase,
        columns: usize,
        gap: usize,
        children: Vec<UiNode>,
    },
    Image(UiImage),
    Blend {
        base: UiBase,
        mode: BlendMode,
        opacity: f64,
        a: UiImage,
        b: UiImage,
        caption: Option<String>,
    },
    Text {
        base: UiBase,
        text: String,
    },
    Caption {
        base: UiBase,
        text: String,
    },
    ChartBar {
        base: UiBase,
        stacked: bool,
        title: Option<String>,
        unit: Option<String>,
        max: Option<f64>,
        bars: Vec<UiBar>,
    },
    ChartSeries {
        base: UiBase,
        area: bool,
        title: Option<String>,
        unit: Option<String>,
        min: Option<f64>,
        max: Option<f64>,
        labels: Option<Vec<String>>,
        series: Vec<UiSeries>,
    },
    Progress {
        base: UiBase,
        label: String,
        value: f64,
        text: Option<String>,
        color: Option<UiColor>,
    },
    KeyValue {
        base: UiBase,
        title: Option<String>,
        rows: Vec<UiKeyValueRow>,
    },
    Status {
        base: UiBase,
        title: Option<String>,
        rows: Vec<UiStatusRow>,
    },
    Metrics {
        base: UiBase,
        title: Option<String>,
        items: Vec<UiMetric>,
    },
    Card {
        base: UiBase,
        title: Option<String>,
        subtitle: Option<String>,
        badge: Option<UiBadge>,
        children: Vec<UiNode>,
    },
    Callout {
        base: UiBase,
        tone: UiCalloutTone,
        title: Option<String>,
        text: String,
    },
    Tabs {
        base: UiBase,
        active: usize,
        items: Vec<UiTabItem>,
    },
    Collapse {
        base: UiBase,
        title: String,
        summary: Option<String>,
        open: bool,
        children: Vec<UiNode>,
    },
    Timeline {
        base: UiBase,
        title: Option<String>,
        items: Vec<UiTimelineItem>,
    },
    Graph {
        base: UiBase,
        title: Option<String>,
        direction: GraphDirection,
        nodes: Vec<UiGraphNode>,
        edges: Vec<UiGraphEdge>,
    },
    Table {
        base: UiBase,
        title: Option<String>,
        columns: Vec<UiTableColumn>,
        rows: Vec<HashMap<String, UiTableCell>>,
    },
}

impl UiNode {
    pub fn base(&self) -> UiBase {
        match self {
            Self::Row { base, .. }
            | Self::Column { base, .. }
            | Self::Grid { base, .. }
            | Self::Blend { base, .. }
            | Self::Text { base, .. }
            | Self::Caption { base, .. }
            | Self::ChartBar { base, .. }
            | Self::ChartSeries { base, .. }
            | Self::Progress { base, .. }
            | Self::KeyValue { base, .. }
            | Self::Status { base, .. }
            | Self::Metrics { base, .. }
            | Self::Card { base, .. }
            | Self::Callout { base, .. }
            | Self::Tabs { base, .. }
            | Self::Collapse { base, .. }
            | Self::Timeline { base, .. }
            | Self::Graph { base, .. }
            | Self::Table { base, .. } => *base,
            Self::Image(img) => img.base,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiBlock {
    pub v: u64,
    pub root: UiNode,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiSegment {
    Markdown(String),
    Ui(Box<UiBlock>),
}

pub fn is_local_path(target: &str) -> bool {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some((scheme, _)) = trimmed.split_once("://")
        && !scheme.is_empty()
        && scheme
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic())
        && scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    !(lower.starts_with("data:")
        || lower.starts_with("moxen-context:")
        || lower.starts_with("mailto:"))
}

struct Count {
    nodes: usize,
    images: usize,
}

const EDGE: f64 = 1e-6;

fn parse_text(value: Option<&Value>, required: bool) -> Option<String> {
    let Some(v) = value else {
        return if required { None } else { Some(String::new()) };
    };
    let s = v.as_str()?;
    if s.chars().count() > MAX_TEXT {
        return None;
    }
    Some(s.to_string())
}

fn parse_label(value: Option<&Value>, required: bool) -> Option<String> {
    let Some(v) = value else {
        return if required { None } else { Some(String::new()) };
    };
    let s = v.as_str()?;
    if s.is_empty() || s.chars().count() > MAX_LABEL {
        return None;
    }
    Some(s.to_string())
}

fn parse_optional_label(value: Option<&Value>) -> Option<Option<String>> {
    match value {
        None => Some(None),
        Some(v) => {
            let s = v.as_str()?;
            if s.is_empty() {
                Some(None)
            } else if s.chars().count() > MAX_LABEL {
                None
            } else {
                Some(Some(s.to_string()))
            }
        }
    }
}

fn parse_whole(value: Option<&Value>, min: usize, max: usize, fallback: usize) -> Option<usize> {
    let Some(v) = value else {
        return Some(fallback);
    };
    let n = v.as_f64()?;
    if !n.is_finite() || n.fract() != 0.0 || n < min as f64 || n > max as f64 {
        return None;
    }
    Some(n as usize)
}

fn parse_fraction(value: Option<&Value>) -> Option<f64> {
    let n = value?.as_f64()?;
    if !n.is_finite() || !(0.0..=1.0).contains(&n) {
        return None;
    }
    Some(n)
}

fn parse_finite(value: Option<&Value>) -> Option<f64> {
    let n = value?.as_f64()?;
    n.is_finite().then_some(n)
}

fn parse_amount(value: Option<&Value>) -> Option<f64> {
    let n = parse_finite(value)?;
    (n >= 0.0).then_some(n)
}

fn parse_number_series(value: Option<&Value>, min_len: usize, max_len: usize) -> Option<Vec<f64>> {
    let arr = value?.as_array()?;
    if arr.len() < min_len || arr.len() > max_len {
        return None;
    }
    arr.iter().map(|v| parse_finite(Some(v))).collect()
}

fn parse_color(value: Option<&Value>) -> Option<UiColor> {
    match value {
        None => Some(UiColor::Red),
        Some(v) => UiColor::parse(v.as_str()?),
    }
}

fn parse_optional_color(value: Option<&Value>) -> Option<Option<UiColor>> {
    match value {
        None => Some(None),
        Some(v) => Some(Some(UiColor::parse(v.as_str()?)?)),
    }
}

fn parse_badge(value: Option<&Value>) -> Option<Option<UiBadge>> {
    let Some(v) = value else {
        return Some(None);
    };
    let obj = v.as_object()?;
    Some(Some(UiBadge {
        label: parse_label(obj.get("label"), true)?,
        state: UiState::parse(obj.get("state")?.as_str()?)?,
    }))
}

fn parse_table_cell(value: &Value) -> Option<UiTableCell> {
    if let Some(s) = value.as_str() {
        if s.chars().count() > MAX_TEXT {
            return None;
        }
        return Some(UiTableCell::Text(s.to_string()));
    }
    if let Some(n) = value.as_f64() {
        return n.is_finite().then_some(UiTableCell::Number(n));
    }
    let obj = value.as_object()?;
    Some(UiTableCell::Badge(UiBadge {
        label: parse_label(obj.get("label"), true)?,
        state: UiState::parse(obj.get("state")?.as_str()?)?,
    }))
}

fn parse_shape(value: &Value) -> Option<UiShape> {
    let obj = value.as_object()?;
    let color = parse_color(obj.get("color"))?;
    match obj.get("shape")?.as_str()? {
        "box" | "highlight" => {
            let x = parse_fraction(obj.get("x"))?;
            let y = parse_fraction(obj.get("y"))?;
            let w = parse_fraction(obj.get("w"))?;
            let h = parse_fraction(obj.get("h"))?;
            if w <= 0.0 || h <= 0.0 || x + w > 1.0 + EDGE || y + h > 1.0 + EDGE {
                return None;
            }
            if obj.get("shape")?.as_str()? == "box" {
                Some(UiShape::Box { x, y, w, h, color })
            } else {
                Some(UiShape::Highlight { x, y, w, h, color })
            }
        }
        "arrow" => Some(UiShape::Arrow {
            x1: parse_fraction(obj.get("x1"))?,
            y1: parse_fraction(obj.get("y1"))?,
            x2: parse_fraction(obj.get("x2"))?,
            y2: parse_fraction(obj.get("y2"))?,
            color,
        }),
        _ => None,
    }
}

fn parse_ops(value: Option<&Value>) -> Option<Vec<UiOp>> {
    let Some(v) = value else {
        return Some(Vec::new());
    };
    let arr = v.as_array()?;
    if arr.len() > MAX_OPS {
        return None;
    }
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let obj = entry.as_object()?;
        match obj.get("op")?.as_str()? {
            "crop" => {
                let x = parse_fraction(obj.get("x"))?;
                let y = parse_fraction(obj.get("y"))?;
                let w = parse_fraction(obj.get("w"))?;
                let h = parse_fraction(obj.get("h"))?;
                if w <= 0.0 || h <= 0.0 || x + w > 1.0 + EDGE || y + h > 1.0 + EDGE {
                    return None;
                }
                out.push(UiOp::Crop { x, y, w, h });
            }
            "pad" => {
                let aspect = obj.get("aspect")?.as_f64()?;
                if !aspect.is_finite() || !(0.2..=5.0).contains(&aspect) {
                    return None;
                }
                out.push(UiOp::Pad { aspect });
            }
            "annotate" => {
                let shapes = obj.get("shapes")?.as_array()?;
                if shapes.is_empty() || shapes.len() > MAX_SHAPES {
                    return None;
                }
                let mut parsed = Vec::with_capacity(shapes.len());
                for s in shapes {
                    parsed.push(parse_shape(s)?);
                }
                out.push(UiOp::Annotate { shapes: parsed });
            }
            _ => return None,
        }
    }
    Some(out)
}

fn parse_image(value: &Value, base: UiBase, count: &mut Count) -> Option<UiImage> {
    let obj = value.as_object()?;
    if obj.get("type")?.as_str()? != "image" {
        return None;
    }
    count.images += 1;
    if count.images > MAX_IMAGES {
        return None;
    }
    let src = parse_text(obj.get("src"), true)?;
    if !is_local_path(&src) {
        return None;
    }
    let caption = match obj.get("caption") {
        None => None,
        Some(v) => Some(parse_text(Some(v), true)?),
    };
    Some(UiImage {
        base,
        src,
        alt: parse_text(obj.get("alt"), false)?,
        caption,
        ops: parse_ops(obj.get("ops"))?,
    })
}

fn parse_children(
    obj: &serde_json::Map<String, Value>,
    depth: usize,
    count: &mut Count,
) -> Option<Vec<UiNode>> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let arr = obj.get("children")?.as_array()?;
    if arr.is_empty() || arr.len() > MAX_CHILDREN {
        return None;
    }
    let mut out = Vec::with_capacity(arr.len());
    for child in arr {
        out.push(parse_node(child, depth + 1, count)?);
    }
    Some(out)
}

fn parse_node(value: &Value, depth: usize, count: &mut Count) -> Option<UiNode> {
    let obj = value.as_object()?;
    count.nodes += 1;
    if count.nodes > MAX_NODES {
        return None;
    }
    let mut base = UiBase::default();
    if let Some(w) = obj.get("weight") {
        let weight = w.as_f64()?;
        if !weight.is_finite() || weight <= 0.0 || weight > 12.0 {
            return None;
        }
        base.weight = Some(weight);
    }
    if let Some(sp) = obj.get("span") {
        base.span = Some(parse_whole(Some(sp), 1, MAX_COLUMNS, 1)?);
    }
    match obj.get("type")?.as_str()? {
        "row" => Some(UiNode::Row {
            base,
            gap: parse_whole(obj.get("gap"), 0, 4, 1)?,
            children: parse_children(obj, depth, count)?,
        }),
        "column" => Some(UiNode::Column {
            base,
            gap: parse_whole(obj.get("gap"), 0, 4, 1)?,
            children: parse_children(obj, depth, count)?,
        }),
        "grid" => {
            let columns = parse_whole(obj.get("columns"), 1, MAX_COLUMNS, 2)?;
            let children = parse_children(obj, depth, count)?;
            if children
                .iter()
                .any(|child| child.base().span.unwrap_or(1) > columns)
            {
                return None;
            }
            Some(UiNode::Grid {
                base,
                columns,
                gap: parse_whole(obj.get("gap"), 0, 4, 1)?,
                children,
            })
        }
        "image" => Some(UiNode::Image(parse_image(value, base, count)?)),
        "blend" => {
            let mode = match obj.get("mode")?.as_str()? {
                "overlay" => BlendMode::Overlay,
                "difference" => BlendMode::Difference,
                "wipe" => BlendMode::Wipe,
                _ => return None,
            };
            let opacity = match obj.get("opacity") {
                None => 0.5,
                Some(v) => parse_fraction(Some(v))?,
            };
            count.nodes += 2;
            if count.nodes > MAX_NODES {
                return None;
            }
            let caption = match obj.get("caption") {
                None => None,
                Some(v) => Some(parse_text(Some(v), true)?),
            };
            let a = parse_image(obj.get("a")?, UiBase::default(), count)?;
            let b = parse_image(obj.get("b")?, UiBase::default(), count)?;
            Some(UiNode::Blend {
                base,
                mode,
                opacity,
                a,
                b,
                caption,
            })
        }
        "text" => Some(UiNode::Text {
            base,
            text: parse_text(obj.get("text"), true)?,
        }),
        "caption" => Some(UiNode::Caption {
            base,
            text: parse_text(obj.get("text"), true)?,
        }),
        "chart" => match obj.get("kind")?.as_str()? {
            "bar" | "stacked" => {
                let stacked = obj.get("kind")?.as_str()? == "stacked";
                let arr = obj.get("bars")?.as_array()?;
                if arr.is_empty() || arr.len() > MAX_BARS {
                    return None;
                }
                let mut bars = Vec::with_capacity(arr.len());
                for entry in arr {
                    let row = entry.as_object()?;
                    bars.push(UiBar {
                        label: parse_label(row.get("label"), true)?,
                        value: parse_amount(row.get("value"))?,
                        color: parse_optional_color(row.get("color"))?,
                    });
                }
                let max = match obj.get("max") {
                    None => None,
                    Some(v) => {
                        let n = parse_amount(Some(v))?;
                        if n <= 0.0 {
                            return None;
                        }
                        Some(n)
                    }
                };
                Some(UiNode::ChartBar {
                    base,
                    stacked,
                    title: parse_optional_label(obj.get("title"))?,
                    unit: parse_optional_label(obj.get("unit"))?,
                    max,
                    bars,
                })
            }
            "line" | "area" => {
                let area = obj.get("kind")?.as_str()? == "area";
                let arr = obj.get("series")?.as_array()?;
                if arr.is_empty() || arr.len() > MAX_SERIES {
                    return None;
                }
                let mut series = Vec::with_capacity(arr.len());
                for entry in arr {
                    let row = entry.as_object()?;
                    series.push(UiSeries {
                        label: parse_label(row.get("label"), true)?,
                        values: parse_number_series(row.get("values"), 2, MAX_POINTS)?,
                        color: parse_optional_color(row.get("color"))?,
                    });
                }
                let labels = match obj.get("labels") {
                    None => None,
                    Some(v) => {
                        let arr = v.as_array()?;
                        if arr.len() > MAX_POINTS {
                            return None;
                        }
                        let mut out = Vec::with_capacity(arr.len());
                        for item in arr {
                            out.push(parse_label(Some(item), true)?);
                        }
                        Some(out)
                    }
                };
                let min = match obj.get("min") {
                    None => None,
                    Some(v) => Some(parse_finite(Some(v))?),
                };
                let max = match obj.get("max") {
                    None => None,
                    Some(v) => Some(parse_finite(Some(v))?),
                };
                if let (Some(lo), Some(hi)) = (min, max)
                    && hi <= lo
                {
                    return None;
                }
                Some(UiNode::ChartSeries {
                    base,
                    area,
                    title: parse_optional_label(obj.get("title"))?,
                    unit: parse_optional_label(obj.get("unit"))?,
                    min,
                    max,
                    labels,
                    series,
                })
            }
            _ => None,
        },
        "progress" => Some(UiNode::Progress {
            base,
            label: parse_label(obj.get("label"), true)?,
            value: parse_fraction(obj.get("value"))?,
            text: parse_optional_label(obj.get("text"))?,
            color: parse_optional_color(obj.get("color"))?,
        }),
        "keyvalue" => {
            let arr = obj.get("rows")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_ROWS {
                return None;
            }
            let mut rows = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                rows.push(UiKeyValueRow {
                    key: parse_label(row.get("key"), true)?,
                    value: parse_text(row.get("value"), true)?,
                });
            }
            Some(UiNode::KeyValue {
                base,
                title: parse_optional_label(obj.get("title"))?,
                rows,
            })
        }
        "status" => {
            let arr = obj.get("rows")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_ROWS {
                return None;
            }
            let mut rows = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                rows.push(UiStatusRow {
                    label: parse_label(row.get("label"), true)?,
                    state: UiState::parse(row.get("state")?.as_str()?)?,
                    note: parse_optional_label(row.get("note"))?,
                });
            }
            Some(UiNode::Status {
                base,
                title: parse_optional_label(obj.get("title"))?,
                rows,
            })
        }
        "metrics" => {
            let arr = obj.get("items")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_METRICS {
                return None;
            }
            let mut items = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                let spark = match row.get("spark") {
                    None => None,
                    Some(v) => Some(parse_number_series(Some(v), 2, MAX_SPARK)?),
                };
                items.push(UiMetric {
                    label: parse_label(row.get("label"), true)?,
                    value: parse_label(row.get("value"), true)?,
                    delta: parse_optional_label(row.get("delta"))?,
                    tone: parse_optional_color(row.get("tone"))?,
                    spark,
                });
            }
            Some(UiNode::Metrics {
                base,
                title: parse_optional_label(obj.get("title"))?,
                items,
            })
        }
        "card" => Some(UiNode::Card {
            base,
            title: parse_optional_label(obj.get("title"))?,
            subtitle: parse_optional_label(obj.get("subtitle"))?,
            badge: parse_badge(obj.get("badge"))?,
            children: parse_children(obj, depth, count)?,
        }),
        "callout" => Some(UiNode::Callout {
            base,
            tone: UiCalloutTone::parse(obj.get("tone")?.as_str()?)?,
            title: parse_optional_label(obj.get("title"))?,
            text: parse_text(obj.get("text"), true)?,
        }),
        "tabs" => {
            if depth >= MAX_DEPTH {
                return None;
            }
            let arr = obj.get("items")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_TABS {
                return None;
            }
            let mut items = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                items.push(UiTabItem {
                    label: parse_label(row.get("label"), true)?,
                    content: parse_node(row.get("content")?, depth + 1, count)?,
                });
            }
            let active = parse_whole(obj.get("active"), 0, items.len() - 1, 0)?;
            Some(UiNode::Tabs {
                base,
                active,
                items,
            })
        }
        "collapse" => {
            let open = match obj.get("open") {
                None => false,
                Some(v) => v.as_bool()?,
            };
            Some(UiNode::Collapse {
                base,
                title: parse_label(obj.get("title"), true)?,
                summary: parse_optional_label(obj.get("summary"))?,
                open,
                children: parse_children(obj, depth, count)?,
            })
        }
        "timeline" => {
            let arr = obj.get("items")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_ROWS {
                return None;
            }
            let mut items = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                let detail = match row.get("detail") {
                    None => None,
                    Some(v) => {
                        let s = parse_text(Some(v), true)?;
                        if s.is_empty() { None } else { Some(s) }
                    }
                };
                items.push(UiTimelineItem {
                    label: parse_label(row.get("label"), true)?,
                    state: UiState::parse(row.get("state")?.as_str()?)?,
                    time: parse_optional_label(row.get("time"))?,
                    detail,
                });
            }
            Some(UiNode::Timeline {
                base,
                title: parse_optional_label(obj.get("title"))?,
                items,
            })
        }
        "graph" => {
            let direction = match obj.get("direction") {
                None => GraphDirection::Lr,
                Some(v) => match v.as_str()? {
                    "lr" => GraphDirection::Lr,
                    "tb" => GraphDirection::Tb,
                    _ => return None,
                },
            };
            let arr = obj.get("nodes")?.as_array()?;
            if arr.is_empty() || arr.len() > MAX_GRAPH_NODES {
                return None;
            }
            let mut ids = HashSet::new();
            let mut nodes = Vec::with_capacity(arr.len());
            for entry in arr {
                let row = entry.as_object()?;
                let id = parse_label(row.get("id"), true)?;
                if !ids.insert(id.clone()) {
                    return None;
                }
                nodes.push(UiGraphNode {
                    id,
                    label: parse_label(row.get("label"), true)?,
                    group: parse_optional_label(row.get("group"))?,
                    tone: parse_optional_color(row.get("tone"))?,
                });
            }
            let mut edges = Vec::new();
            if let Some(raw_edges) = obj.get("edges") {
                let arr = raw_edges.as_array()?;
                if arr.len() > MAX_GRAPH_EDGES {
                    return None;
                }
                for entry in arr {
                    let row = entry.as_object()?;
                    let from = parse_label(row.get("from"), true)?;
                    let to = parse_label(row.get("to"), true)?;
                    if !ids.contains(&from) || !ids.contains(&to) {
                        return None;
                    }
                    edges.push(UiGraphEdge {
                        from,
                        to,
                        label: parse_optional_label(row.get("label"))?,
                    });
                }
            }
            Some(UiNode::Graph {
                base,
                title: parse_optional_label(obj.get("title"))?,
                direction,
                nodes,
                edges,
            })
        }
        "table" => {
            let col_arr = obj.get("columns")?.as_array()?;
            if col_arr.is_empty() || col_arr.len() > MAX_TABLE_COLUMNS {
                return None;
            }
            let mut seen = HashSet::new();
            let mut columns = Vec::with_capacity(col_arr.len());
            for entry in col_arr {
                let row = entry.as_object()?;
                let key = parse_label(row.get("key"), true)?;
                if !seen.insert(key.clone()) {
                    return None;
                }
                let align = match row.get("align") {
                    None => TableAlign::Left,
                    Some(v) => match v.as_str()? {
                        "left" => TableAlign::Left,
                        "right" => TableAlign::Right,
                        _ => return None,
                    },
                };
                let bar = match row.get("bar") {
                    None => false,
                    Some(v) => v.as_bool()?,
                };
                columns.push(UiTableColumn {
                    key,
                    label: parse_label(row.get("label"), true)?,
                    align,
                    bar,
                    unit: parse_optional_label(row.get("unit"))?,
                });
            }
            let row_arr = obj.get("rows")?.as_array()?;
            if row_arr.is_empty() || row_arr.len() > MAX_ROWS {
                return None;
            }
            let mut rows = Vec::with_capacity(row_arr.len());
            for entry in row_arr {
                let obj = entry.as_object()?;
                let mut cells = HashMap::new();
                for col in &columns {
                    if let Some(v) = obj.get(&col.key) {
                        cells.insert(col.key.clone(), parse_table_cell(v)?);
                    }
                }
                rows.push(cells);
            }
            Some(UiNode::Table {
                base,
                title: parse_optional_label(obj.get("title"))?,
                columns,
                rows,
            })
        }
        _ => None,
    }
}

pub fn parse_ui_block(json: &str) -> Option<UiBlock> {
    if json.len() > MAX_BYTES {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let obj = value.as_object()?;
    if obj.get("v")?.as_u64()? != UI_BLOCK_VERSION {
        return None;
    }
    let mut count = Count {
        nodes: 0,
        images: 0,
    };
    let root = parse_node(obj.get("root")?, 1, &mut count)?;
    Some(UiBlock {
        v: UI_BLOCK_VERSION,
        root,
    })
}

fn opening_fence(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line
        .strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line);
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == ch as u8).count();
    if count < 3 {
        return None;
    }
    Some((ch, count, trimmed[count..].trim()))
}

fn is_closing_fence(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line
        .strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line);
    let count = trimmed.bytes().take_while(|&b| b == ch as u8).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

/// Splits a reply into markdown segments and valid `moxen-ui` blocks in order.
pub fn split_ui_blocks(source: &str) -> Vec<UiSegment> {
    if !source.contains(UI_BLOCK_LANGUAGE) {
        return vec![UiSegment::Markdown(source.to_string())];
    }
    let lines: Vec<&str> = source.split('\n').collect();
    let mut segments = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    let flush = |pending: &mut Vec<&str>, segments: &mut Vec<UiSegment>| {
        if !pending.is_empty() {
            segments.push(UiSegment::Markdown(pending.join("\n")));
            pending.clear();
        }
    };
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let Some((ch, len, lang)) = opening_fence(line) else {
            pending.push(line);
            at += 1;
            continue;
        };
        let mut end = at + 1;
        while end < lines.len() && !is_closing_fence(lines[end], ch, len) {
            end += 1;
        }
        let closed = end < lines.len();
        let block = if closed && lang == UI_BLOCK_LANGUAGE {
            parse_ui_block(&lines[at + 1..end].join("\n"))
        } else {
            None
        };
        if let Some(block) = block {
            flush(&mut pending, &mut segments);
            segments.push(UiSegment::Ui(Box::new(block)));
        } else {
            let stop = if closed { end + 1 } else { lines.len() };
            pending.extend_from_slice(&lines[at..stop]);
        }
        at = if closed { end + 1 } else { lines.len() };
    }
    flush(&mut pending, &mut segments);
    segments
}

/// Collects every local image path referenced anywhere inside a `moxen-ui` block.
pub fn collect_image_paths(block: &UiBlock) -> Vec<String> {
    fn walk(node: &UiNode, out: &mut Vec<String>) {
        match node {
            UiNode::Row { children, .. }
            | UiNode::Column { children, .. }
            | UiNode::Grid { children, .. }
            | UiNode::Card { children, .. }
            | UiNode::Collapse { children, .. } => {
                for child in children {
                    walk(child, out);
                }
            }
            UiNode::Tabs { items, .. } => {
                for tab in items {
                    walk(&tab.content, out);
                }
            }
            UiNode::Image(img) => out.push(img.src.clone()),
            UiNode::Blend { a, b, .. } => {
                out.push(a.src.clone());
                out.push(b.src.clone());
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(&block.root, &mut out);
    out
}

/// Topological rank layers for a directed graph (handles cycles via bounded
/// longest-path relaxation, matching `src/tui/model/uidata.ts:graphLayers`).
pub fn graph_layers(nodes: &[UiGraphNode], edges: &[UiGraphEdge]) -> Vec<Vec<usize>> {
    let mut rank: HashMap<&str, usize> = nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let max_rank = nodes.len().saturating_sub(1);
    for _ in 0..nodes.len() {
        let mut changed = false;
        for edge in edges {
            let next = (rank.get(edge.from.as_str()).copied().unwrap_or(0) + 1).min(max_rank);
            if let Some(slot) = rank.get_mut(edge.to.as_str())
                && next > *slot
            {
                *slot = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut layers: Vec<Vec<usize>> = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        let r = rank.get(node.id.as_str()).copied().unwrap_or(0);
        if layers.len() <= r {
            layers.resize_with(r + 1, Vec::new);
        }
        layers[r].push(idx);
    }
    layers.into_iter().filter(|l| !l.is_empty()).collect()
}

/// Processed RGBA image output from `apply_ops`, `blend_images`, `wipe_images`,
/// or chart/sparkline rasterizers.
#[derive(Clone, Debug)]
pub struct ProcessedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl ProcessedImage {
    pub fn to_png(&self) -> Option<Vec<u8>> {
        let img = ::image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())?;
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ::image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    }
}

fn cap_pixels(img: ::image::RgbaImage) -> ::image::RgbaImage {
    let total = img.width() as u64 * img.height() as u64;
    if total <= MAX_OUTPUT_PIXELS {
        return img;
    }
    let scale = (MAX_OUTPUT_PIXELS as f64 / total as f64).sqrt();
    let nw = ((img.width() as f64 * scale).round() as u32).max(1);
    let nh = ((img.height() as f64 * scale).round() as u32).max(1);
    ::image::imageops::resize(&img, nw, nh, ::image::imageops::FilterType::Triangle)
}

fn composite_over(base: &mut ::image::RgbaImage, x: i32, y: i32, rgb: [u8; 3], alpha: u8) {
    if x < 0 || y < 0 || x >= base.width() as i32 || y >= base.height() as i32 {
        return;
    }
    let px = base.get_pixel_mut(x as u32, y as u32);
    if alpha == 255 {
        *px = ::image::Rgba([rgb[0], rgb[1], rgb[2], 255]);
        return;
    }
    let over = alpha as f32 / 255.0;
    let below = px[3] as f32 / 255.0;
    let out_a = over + below * (1.0 - over);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = (rgb[c] as f32 * over + px[c] as f32 * below * (1.0 - over)) / out_a;
        px[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    px[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn draw_shapes(img: &mut ::image::RgbaImage, shapes: &[UiShape]) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let thick = (w.min(h) as f32 / 32.0).round().max(3.0) as i32;
    let fill_rect = |img: &mut ::image::RgbaImage,
                     x0: i32,
                     y0: i32,
                     x1: i32,
                     y1: i32,
                     rgb: [u8; 3],
                     alpha: u8| {
        for y in y0.max(0)..y1.min(h) {
            for x in x0.max(0)..x1.min(w) {
                composite_over(img, x, y, rgb, alpha);
            }
        }
    };
    let draw_line =
        |img: &mut ::image::RgbaImage, ax: f32, ay: f32, bx: f32, by: f32, rgb: [u8; 3]| {
            let steps = ((bx - ax).hypot(by - ay)).ceil().max(1.0) as i32;
            let half = thick / 2;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                let cx = (ax + (bx - ax) * t).round() as i32;
                let cy = (ay + (by - ay) * t).round() as i32;
                fill_rect(
                    img,
                    cx - half,
                    cy - half,
                    cx - half + thick,
                    cy - half + thick,
                    rgb,
                    255,
                );
            }
        };
    for shape in shapes {
        match *shape {
            UiShape::Box {
                x,
                y,
                w: sw,
                h: sh,
                color,
            } => {
                let rgb = color.rgb();
                let x0 = (x * w as f64).round() as i32;
                let y0 = (y * h as f64).round() as i32;
                let x1 = ((x + sw) * w as f64).round() as i32;
                let y1 = ((y + sh) * h as f64).round() as i32;
                fill_rect(img, x0, y0, x1, y0 + thick, rgb, 255);
                fill_rect(img, x0, y1 - thick, x1, y1, rgb, 255);
                fill_rect(img, x0, y0, x0 + thick, y1, rgb, 255);
                fill_rect(img, x1 - thick, y0, x1, y1, rgb, 255);
            }
            UiShape::Highlight {
                x,
                y,
                w: sw,
                h: sh,
                color,
            } => {
                let rgb = color.rgb();
                let x0 = (x * w as f64).round() as i32;
                let y0 = (y * h as f64).round() as i32;
                let x1 = ((x + sw) * w as f64).round() as i32;
                let y1 = ((y + sh) * h as f64).round() as i32;
                fill_rect(img, x0, y0, x1, y1, rgb, 90);
            }
            UiShape::Arrow {
                x1,
                y1,
                x2,
                y2,
                color,
            } => {
                let rgb = color.rgb();
                let ax = (x1 * w as f64) as f32;
                let ay = (y1 * h as f64) as f32;
                let bx = (x2 * w as f64) as f32;
                let by = (y2 * h as f64) as f32;
                draw_line(img, ax, ay, bx, by, rgb);
                let angle = (by - ay).atan2(bx - ax);
                let head = (thick as f32 * 4.0).max(12.0);
                for spread in [0.45_f32, -0.45_f32] {
                    let hx = bx - head * (angle + spread).cos();
                    let hy = by - head * (angle + spread).sin();
                    draw_line(img, bx, by, hx, hy, rgb);
                }
            }
        }
    }
}

/// Applies `moxen-ui` image operations (`crop`, `pad`, `annotate`) in order.
pub fn apply_ops(image: &Image, ops: &[UiOp]) -> Option<ProcessedImage> {
    let mut img = ::image::load_from_memory(&image.bytes).ok()?.to_rgba8();
    for op in ops {
        match op {
            UiOp::Crop { x, y, w, h } => {
                let iw = img.width();
                let ih = img.height();
                let left = ((x * iw as f64).round() as u32).min(iw.saturating_sub(1));
                let top = ((y * ih as f64).round() as u32).min(ih.saturating_sub(1));
                let cw = ((w * iw as f64).round() as u32)
                    .max(1)
                    .min(iw.saturating_sub(left).max(1));
                let ch = ((h * ih as f64).round() as u32)
                    .max(1)
                    .min(ih.saturating_sub(top).max(1));
                img = ::image::imageops::crop_imm(&img, left, top, cw, ch).to_image();
            }
            UiOp::Pad { aspect } => {
                let iw = img.width() as f64;
                let ih = img.height() as f64;
                let wanted_w = ih * aspect;
                if (wanted_w - iw).abs() >= 1.0 {
                    let (nw, nh) = if wanted_w > iw {
                        (wanted_w.ceil() as u32, img.height())
                    } else {
                        (img.width(), (iw / aspect).ceil() as u32)
                    };
                    let mut canvas =
                        ::image::RgbaImage::from_pixel(nw, nh, ::image::Rgba([0, 0, 0, 0]));
                    let ox = (nw - img.width()) / 2;
                    let oy = (nh - img.height()) / 2;
                    ::image::imageops::overlay(&mut canvas, &img, ox as i64, oy as i64);
                    img = canvas;
                }
            }
            UiOp::Annotate { shapes } => {
                draw_shapes(&mut img, shapes);
            }
        }
    }
    let img = cap_pixels(img);
    Some(ProcessedImage {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

/// Blends two processed images (`Overlay`, `Difference`, or `Wipe` at `split`).
pub fn blend_images(
    a: &ProcessedImage,
    b: &ProcessedImage,
    mode: BlendMode,
    param: f64,
) -> Option<ProcessedImage> {
    let img_a = ::image::RgbaImage::from_raw(a.width, a.height, a.rgba.clone())?;
    let img_b_raw = ::image::RgbaImage::from_raw(b.width, b.height, b.rgba.clone())?;
    let img_b = if img_b_raw.width() != img_a.width() || img_b_raw.height() != img_a.height() {
        ::image::imageops::resize(
            &img_b_raw,
            img_a.width(),
            img_a.height(),
            ::image::imageops::FilterType::Triangle,
        )
    } else {
        img_b_raw
    };
    let mut out = img_a;
    let w = out.width();
    let split_x = ((param.clamp(0.0, 1.0) * w as f64).round() as u32).min(w);
    let alpha = param.clamp(0.0, 1.0) as f32;
    for (y, row_b) in img_b.rows().enumerate() {
        for (x, pb) in row_b.enumerate() {
            let pa = out.get_pixel_mut(x as u32, y as u32);
            match mode {
                BlendMode::Overlay => {
                    let over = (pb[3] as f32 / 255.0) * alpha;
                    let below = pa[3] as f32 / 255.0;
                    let out_a = over + below * (1.0 - over);
                    if out_a > 0.0 {
                        for c in 0..3 {
                            let v =
                                (pb[c] as f32 * over + pa[c] as f32 * below * (1.0 - over)) / out_a;
                            pa[c] = v.round().clamp(0.0, 255.0) as u8;
                        }
                        pa[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
                BlendMode::Difference => {
                    for c in 0..3 {
                        pa[c] = pa[c].abs_diff(pb[c]);
                    }
                    pa[3] = 255;
                }
                BlendMode::Wipe => {
                    if x as u32 >= split_x {
                        *pa = *pb;
                    }
                }
            }
        }
    }
    let out = cap_pixels(out);
    Some(ProcessedImage {
        width: out.width(),
        height: out.height(),
        rgba: out.into_raw(),
    })
}

fn draw_aa_segment(
    img: &mut ::image::RgbaImage,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    radius: f32,
    rgb: [u8; 3],
) {
    let min_x = (ax.min(bx) - radius - 1.0).floor().max(0.0) as i32;
    let max_x = (ax.max(bx) + radius + 1.0)
        .ceil()
        .min(img.width() as f32 - 1.0) as i32;
    let min_y = (ay.min(by) - radius - 1.0).floor().max(0.0) as i32;
    let max_y = (ay.max(by) + radius + 1.0)
        .ceil()
        .min(img.height() as f32 - 1.0) as i32;
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if len2 > 1e-6 {
                (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cx = ax + dx * t;
            let cy = ay + dy * t;
            let dist = (px - cx).hypot(py - cy);
            let cov = (radius + 0.75 - dist).clamp(0.0, 1.0);
            if cov > 0.01 {
                composite_over(img, x, y, rgb, (cov * 255.0).round() as u8);
            }
        }
    }
}

fn draw_aa_disc(img: &mut ::image::RgbaImage, cx: f32, cy: f32, radius: f32, rgb: [u8; 3]) {
    let min_x = (cx - radius - 1.0).floor().max(0.0) as i32;
    let max_x = (cx + radius + 1.0).ceil().min(img.width() as f32 - 1.0) as i32;
    let min_y = (cy - radius - 1.0).floor().max(0.0) as i32;
    let max_y = (cy + radius + 1.0).ceil().min(img.height() as f32 - 1.0) as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dist = ((x as f32 + 0.5) - cx).hypot((y as f32 + 0.5) - cy);
            let cov = (radius + 0.75 - dist).clamp(0.0, 1.0);
            if cov > 0.01 {
                composite_over(img, x, y, rgb, (cov * 255.0).round() as u8);
            }
        }
    }
}

/// Renders an antialiased multi-series line/area chart into an RGBA buffer.
pub fn raster_series_chart(
    width: u32,
    height: u32,
    series: &[([u8; 3], &[f64])],
    area: bool,
    min: f64,
    max: f64,
    grid_rgb: [u8; 3],
) -> ProcessedImage {
    let w = width.max(64);
    let h = height.max(48);
    let mut img = ::image::RgbaImage::from_pixel(w, h, ::image::Rgba([0, 0, 0, 0]));
    let pad_x = 12.0_f32;
    let pad_y = 14.0_f32;
    let plot_w = (w as f32 - pad_x * 2.0).max(1.0);
    let plot_h = (h as f32 - pad_y * 2.0).max(1.0);
    let bottom = pad_y + plot_h;
    // Four crisp horizontal gridlines.
    for step in 0..=3 {
        let gy = (pad_y + plot_h * (step as f32 / 3.0)).round() as i32;
        for x in (pad_x as i32)..((pad_x + plot_w) as i32) {
            composite_over(&mut img, x, gy, grid_rgb, 36);
        }
    }
    let span = (max - min).max(1e-9);
    for &(rgb, values) in series {
        if values.len() < 2 {
            continue;
        }
        let pts: Vec<(f32, f32)> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = pad_x + plot_w * (i as f32 / (values.len() - 1) as f32);
                let norm = ((v - min) / span).clamp(0.0, 1.0) as f32;
                let y = bottom - norm * plot_h;
                (x, y)
            })
            .collect();
        if area {
            for seg in pts.windows(2) {
                let (x0, y0) = seg[0];
                let (x1, y1) = seg[1];
                let xi0 = x0.floor().max(0.0) as i32;
                let xi1 = x1.ceil().min(w as f32 - 1.0) as i32;
                for x in xi0..=xi1 {
                    let t = if (x1 - x0).abs() > 1e-4 {
                        ((x as f32 - x0) / (x1 - x0)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let top_y = (y0 + (y1 - y0) * t).round() as i32;
                    let bot_y = bottom.round() as i32;
                    let total_h = (bot_y - top_y).max(1) as f32;
                    for y in top_y.max(0)..bot_y.min(h as i32) {
                        let fade = 1.0 - ((y - top_y) as f32 / total_h);
                        let alpha = (fade * 58.0 + 10.0).round() as u8;
                        composite_over(&mut img, x, y, rgb, alpha);
                    }
                }
            }
        }
        for seg in pts.windows(2) {
            draw_aa_segment(&mut img, seg[0].0, seg[0].1, seg[1].0, seg[1].1, 2.2, rgb);
        }
        if pts.len() <= 24 {
            for &(px, py) in &pts {
                draw_aa_disc(&mut img, px, py, 3.6, rgb);
            }
        }
    }
    ProcessedImage {
        width: w,
        height: h,
        rgba: img.into_raw(),
    }
}

/// Renders an antialiased mini sparkline curve with subtle translucent fill.
pub fn raster_sparkline(width: u32, height: u32, values: &[f64], rgb: [u8; 3]) -> ProcessedImage {
    let w = width.max(24);
    let h = height.max(16);
    let mut img = ::image::RgbaImage::from_pixel(w, h, ::image::Rgba([0, 0, 0, 0]));
    if values.len() < 2 {
        return ProcessedImage {
            width: w,
            height: h,
            rgba: img.into_raw(),
        };
    }
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (hi - lo).max(1e-9);
    let pad = 4.0_f32;
    let pw = (w as f32 - pad * 2.0).max(1.0);
    let ph = (h as f32 - pad * 2.0).max(1.0);
    let bottom = pad + ph;
    let pts: Vec<(f32, f32)> = values
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = pad + pw * (i as f32 / (values.len() - 1) as f32);
            let norm = if (hi - lo).abs() < 1e-9 {
                0.5
            } else {
                ((v - lo) / span).clamp(0.0, 1.0) as f32
            };
            (x, bottom - norm * ph)
        })
        .collect();
    for seg in pts.windows(2) {
        let (x0, y0) = seg[0];
        let (x1, y1) = seg[1];
        for x in (x0.floor().max(0.0) as i32)..=(x1.ceil().min(w as f32 - 1.0) as i32) {
            let t = if (x1 - x0).abs() > 1e-4 {
                ((x as f32 - x0) / (x1 - x0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let top_y = (y0 + (y1 - y0) * t).round() as i32;
            for y in top_y.max(0)..(bottom.round() as i32).min(h as i32) {
                composite_over(&mut img, x, y, rgb, 32);
            }
        }
        draw_aa_segment(&mut img, x0, y0, x1, y1, 1.8, rgb);
    }
    ProcessedImage {
        width: w,
        height: h,
        rgba: img.into_raw(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::{ImageFormat, encode_png_for_tests};

    #[test]
    fn parses_v1_blocks_and_splits_markdown_fences() {
        let raw = r#"Before.

```moxen-ui
{"v":1,"root":{"type":"column","children":[{"type":"row","children":[{"type":"image","src":"/tmp/a.png","caption":"Before"},{"type":"image","src":"/tmp/b.png","ops":[{"op":"crop","x":0,"y":0,"w":0.5,"h":0.5}]}]},{"type":"progress","label":"Checks","value":0.75,"text":"3 of 4","color":"green"}]}}
```

After."#;
        let segs = split_ui_blocks(raw);
        assert_eq!(segs.len(), 3);
        let UiSegment::Ui(block) = &segs[1] else {
            panic!("expected ui block");
        };
        assert_eq!(collect_image_paths(block), vec!["/tmp/a.png", "/tmp/b.png"]);
    }

    #[test]
    fn parses_all_rich_retrocompatible_primitives_and_collects_nested_images() {
        let json = r#"{
          "v": 1,
          "root": {
            "type": "column",
            "children": [
              {"type":"chart","kind":"stacked","title":"Budget","bars":[{"label":"A","value":60,"color":"blue"},{"label":"B","value":40,"color":"green"}]},
              {"type":"chart","kind":"area","title":"Latency","unit":"ms","labels":["t1","t2","t3"],"series":[{"label":"p95","color":"blue","values":[45,38,31]}]},
              {"type":"metrics","items":[{"label":"p95","value":"31 ms","delta":"-31%","tone":"green","spark":[45,38,31]}]},
              {"type":"blend","mode":"wipe","a":{"type":"image","src":"/tmp/a.png"},"b":{"type":"image","src":"/tmp/b.png"}},
              {"type":"callout","tone":"info","title":"Note","text":"Rendered natively on both clients."},
              {"type":"card","title":"Summary","badge":{"label":"OK","state":"done"},"children":[{"type":"tabs","items":[{"label":"Tab 1","content":{"type":"image","src":"/tmp/c.png"}}]}]},
              {"type":"collapse","title":"More","children":[{"type":"timeline","items":[{"label":"Step 1","time":"12:00","state":"done","detail":"Passed"}]}]},
              {"type":"graph","direction":"lr","nodes":[{"id":"a","label":"Client"},{"id":"b","label":"Server"}],"edges":[{"from":"a","to":"b","label":"WS"}]},
              {"type":"table","columns":[{"key":"m","label":"Model"},{"key":"ms","label":"p95","align":"right","bar":true,"unit":"ms"}],"rows":[{"m":"Neon","ms":31}]}
            ]
          }
        }"#;
        let block = parse_ui_block(json).expect("rich block parses");
        assert_eq!(
            collect_image_paths(&block),
            vec!["/tmp/a.png", "/tmp/b.png", "/tmp/c.png"]
        );
    }

    #[test]
    fn keeps_invalid_or_url_blocks_as_markdown() {
        let bad = "```moxen-ui\n{\"v\":1,\"root\":{\"type\":\"image\",\"src\":\"https://example.com/a.png\"}}\n```";
        assert_eq!(split_ui_blocks(bad), vec![UiSegment::Markdown(bad.into())]);
    }

    #[test]
    fn applies_crop_pad_annotate_difference_wipe_and_rasterizes_charts() {
        let mut png_a = Cursor::new(Vec::new());
        let red: Vec<u8> = std::iter::repeat_n([255u8, 0, 0, 255], 40 * 20)
            .flatten()
            .collect();
        encode_png_for_tests(40, 20, &red, &mut png_a);
        let img_a = Image::from_bytes(ImageFormat::Png, png_a.into_inner());
        let mut png_b = Cursor::new(Vec::new());
        let blue: Vec<u8> = std::iter::repeat_n([0u8, 0, 255, 255], 40 * 20)
            .flatten()
            .collect();
        encode_png_for_tests(40, 20, &blue, &mut png_b);
        let img_b = Image::from_bytes(ImageFormat::Png, png_b.into_inner());

        let pa = apply_ops(
            &img_a,
            &[
                UiOp::Crop {
                    x: 0.0,
                    y: 0.0,
                    w: 0.5,
                    h: 1.0,
                },
                UiOp::Pad { aspect: 2.0 },
                UiOp::Annotate {
                    shapes: vec![UiShape::Box {
                        x: 0.1,
                        y: 0.1,
                        w: 0.5,
                        h: 0.5,
                        color: UiColor::Blue,
                    }],
                },
            ],
        )
        .expect("processed a");
        let pb = apply_ops(&img_b, &[]).expect("processed b");
        let diff = blend_images(&pa, &pa, BlendMode::Difference, 1.0).expect("diff");
        assert_eq!(&diff.rgba[0..4], &[0, 0, 0, 255]);
        let wiped = blend_images(&pa, &pb, BlendMode::Wipe, 0.5).expect("wipe");
        assert_eq!(
            wiped.rgba[((10 * 40 + 35) * 4) + 2],
            255,
            "right side shows B"
        );
        let chart = raster_series_chart(
            200,
            100,
            &[([60, 140, 240], &[10.0, 20.0, 15.0])],
            true,
            0.0,
            25.0,
            [200, 200, 200],
        );
        assert_eq!((chart.width, chart.height), (200, 100));
        let spark = raster_sparkline(80, 24, &[1.0, 3.0, 2.0, 5.0], [60, 190, 90]);
        assert_eq!((spark.width, spark.height), (80, 24));
    }
}
