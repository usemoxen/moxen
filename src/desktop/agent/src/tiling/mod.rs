//! The research run's tiling window manager, as a model with no UI in it.
//!
//! A run's panes (one per researcher, critic and finalizer) are arranged in a
//! binary split tree: every [`Node::Split`] cuts its rect in two along one axis
//! at a ratio, and every [`Node::Leaf`] is a pane. The tree is the *person's*
//! arrangement and is never thrown away: what the window shows is derived from
//! it each frame by [`Layout::fit`], which moves the panes that no longer have
//! a usable size out to the overflow strip. Growing the window again brings the
//! same panes back in the same places, with the same ratios, because the tree
//! was only read, never pruned.
//!
//! What lives here: the tree and its ratios, the minimum pane size, the
//! automatic grid an untouched run starts in, fitting to an area, resolving a
//! drop zone, moving a pane, swapping two, closing one to the strip, expanding
//! one and putting it back, and a JSON form so a layout can be saved per thread
//! later (nothing writes a file).

#[cfg(test)]
mod tests;

use serde_json::{Value, json};

/// A pane's id: the child thread's key in the run's fixtures.
pub type Pane = String;

/// The smallest a pane stays usable at, in points.
pub const MIN_W: f32 = 380.;
pub const MIN_H: f32 = 260.;
/// The space between two panes. Its middle is the divider the person drags.
pub const GAP: f32 = 8.;
/// How finely a ratio is kept, so a dragged divider lands on stable numbers.
const RATIO_STEP: f32 = 1. / 1000.;

/// Which way a split cuts its rect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Side by side: the cut is vertical, the panes run left to right.
    Row,
    /// Stacked: the cut is horizontal, the panes run top to bottom.
    Col,
}

impl Dir {
    pub fn is_row(self) -> bool {
        self == Self::Row
    }

    /// The direction a drop zone insists on, when it sits beside a pane.
    pub fn of_zone(zone: DropZone) -> Self {
        match zone {
            DropZone::Left | DropZone::Right => Self::Row,
            DropZone::Top | DropZone::Bottom | DropZone::Center => Self::Col,
        }
    }
}

/// Where a dragged pane would land on another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    Left,
    Right,
    Top,
    Bottom,
    /// The middle: the two panes trade places.
    Center,
}

/// A rectangle in the pane area's own points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Whether a point in the area's points is inside, the far edges included.
    pub fn holds(self, at: (f32, f32)) -> bool {
        at.0 >= self.x && at.0 <= self.right() && at.1 >= self.y && at.1 <= self.bottom()
    }

    /// Whether the pane in this rect keeps its minimum usable size.
    pub fn usable(self) -> bool {
        self.w + 0.01 >= MIN_W && self.h + 0.01 >= MIN_H
    }
}

/// One node of a run's arrangement.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(Pane),
    Split {
        dir: Dir,
        /// The share of the split's extent the first child takes, 0 to 1.
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    pub fn leaf(pane: impl Into<Pane>) -> Self {
        Self::Leaf(pane.into())
    }

    fn split(dir: Dir, ratio: f32, first: Node, second: Node) -> Self {
        Self::Split {
            dir,
            ratio: ratio.clamp(RATIO_STEP, 1. - RATIO_STEP),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    /// Every pane under this node, in reading order.
    pub fn panes(&self) -> Vec<Pane> {
        let mut out = Vec::new();
        self.walk(&mut out);
        out
    }

    fn walk(&self, out: &mut Vec<Pane>) {
        match self {
            Self::Leaf(pane) => out.push(pane.clone()),
            Self::Split { first, second, .. } => {
                first.walk(out);
                second.walk(out);
            }
        }
    }

    pub fn holds(&self, pane: &str) -> bool {
        match self {
            Self::Leaf(leaf) => leaf == pane,
            Self::Split { first, second, .. } => first.holds(pane) || second.holds(pane),
        }
    }

    /// The smallest extent this node needs along `dir`: a leaf needs a whole
    /// pane, a split the sum of its children plus the gap between them.
    fn min_extent(&self, dir: Dir) -> f32 {
        match self {
            Self::Leaf(_) if dir.is_row() => MIN_W,
            Self::Leaf(_) => MIN_H,
            Self::Split {
                dir: split_dir,
                first,
                second,
                ..
            } if *split_dir == dir => first.min_extent(dir) + GAP + second.min_extent(dir),
            Self::Split { .. } => {
                if dir.is_row() {
                    MIN_W
                } else {
                    MIN_H
                }
            }
        }
    }
}

/// A pane placed in the area, at the rect it was fitted to.
pub type Placed = (Pane, Rect);

/// One draggable divider: the split it belongs to, named by the pane on each
/// side of it, and the strip of area it can be grabbed in.
///
/// Naming it by panes rather than by a path through the tree is what keeps a
/// divider draggable while panes are pruned to the overflow strip: pruning
/// renumbers paths, but the two panes either side of a cut are still the two
/// panes either side of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// The last pane of the split's first child.
    pub before: Pane,
    /// The first pane of the split's second child.
    pub after: Pane,
    pub dir: Dir,
    pub rect: Rect,
}

impl Divider {
    /// A stable key for the element that carries the divider.
    pub fn key(&self) -> String {
        format!("divider-{}-{}", self.before, self.after)
    }
}

/// What the window should draw for a layout in one area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fitted {
    /// The panes on screen, in reading order.
    pub panes: Vec<Placed>,
    pub dividers: Vec<Divider>,
    /// Panes waiting in the overflow strip: the ones the person parked, then
    /// the ones this area is too small to hold.
    pub overflow: Vec<Pane>,
    /// How many of `overflow` were parked by the person rather than by the
    /// area's size.
    pub parked: usize,
}

impl Fitted {
    pub fn rect_of(&self, pane: &str) -> Option<Rect> {
        self.panes
            .iter()
            .find(|(name, _)| name == pane)
            .map(|(_, rect)| *rect)
    }

    /// The pane under a point in the area's points.
    pub fn pane_at(&self, at: (f32, f32)) -> Option<&Pane> {
        self.panes
            .iter()
            .find(|(_, rect)| rect.holds(at))
            .map(|(pane, _)| pane)
    }
}

/// A run's arrangement: the split tree, the panes parked in the strip, and the
/// one pane that stands expanded over all of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    tree: Option<Node>,
    overflow: Vec<Pane>,
    expanded: Option<Pane>,
    /// Whether the tree is still the grid this model built for the area rather
    /// than one the person has placed. An untouched grid reflows when the area
    /// changes — the panes that no longer fit wait, and the rest spread out
    /// again — where a placed arrangement only loses panes and keeps its cuts.
    auto: bool,
}

impl Layout {
    /// The grid `panes` fall into at `area`, as an untouched run starts.
    pub fn auto(panes: &[Pane], area: Rect) -> Self {
        Self {
            tree: auto_tree(panes, area),
            overflow: Vec::new(),
            expanded: None,
            auto: true,
        }
    }

    /// The panes the person parked in the strip.
    pub fn parked(&self) -> &[Pane] {
        &self.overflow
    }

    /// Every placed pane, in reading order, whether or not the area fits it.
    pub fn panes(&self) -> Vec<Pane> {
        self.tree.as_ref().map(Node::panes).unwrap_or_default()
    }

    pub fn expanded(&self) -> Option<&Pane> {
        self.expanded.as_ref()
    }

    /// Where every pane and divider goes in `area`, and what waits in the
    /// strip. Derived from the tree alone, so calling it twice answers the
    /// same thing.
    pub fn fit(&self, area: Rect) -> Fitted {
        if let Some(expanded) = &self.expanded {
            return Fitted {
                panes: vec![(expanded.clone(), area)],
                dividers: Vec::new(),
                overflow: self.overflow.clone(),
                parked: self.overflow.len(),
            };
        }
        // An untouched grid reflows to the largest grid the area holds: the
        // panes at the end of the run wait, and the rest spread out over the
        // whole area again rather than staying in a half-empty row.
        if self.auto {
            let all = self.panes();
            for count in (1..=all.len()).rev() {
                let tree = auto_tree(&all[..count], area);
                let mut panes = Vec::new();
                let mut dividers = Vec::new();
                if let Some(tree) = &tree {
                    place(tree, area, &mut panes, &mut dividers);
                }
                if panes.iter().all(|(_, rect)| rect.usable()) {
                    let mut overflow = self.overflow.clone();
                    overflow.extend(all.into_iter().skip(count));
                    return Fitted {
                        panes,
                        dividers,
                        overflow,
                        parked: self.overflow.len(),
                    };
                }
            }
        }
        let mut tree = self.tree.clone();
        let mut pushed: Vec<Pane> = Vec::new();
        while let Some(node) = tree.take() {
            let mut panes = Vec::new();
            let mut dividers = Vec::new();
            place(&node, area, &mut panes, &mut dividers);
            let last = panes.iter().rposition(|(_, rect)| !rect.usable());
            // One pane stays whatever the area: an empty pane area would say
            // less than a cramped one.
            let Some(at) = last.filter(|_| panes.len() > 1) else {
                tree = Some(node);
                break;
            };
            let pane = panes[at].0.clone();
            let kept = remove(node, &pane);
            pushed.push(pane);
            // What is left of a row the drop emptied shares its room out
            // evenly, so a column of two keeps two usable panes rather than a
            // tall one and a sliver.
            tree = kept.map(normalise);
        }
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        if let Some(node) = &tree {
            place(node, area, &mut panes, &mut dividers);
        }
        let mut overflow = self.overflow.clone();
        overflow.extend(pushed);
        Fitted {
            panes,
            dividers,
            overflow,
            parked: self.overflow.len(),
        }
    }

    /// Takes a pane out of the arrangement and parks it in the strip. A pane
    /// that is not placed stays where it is; one that is expanded folds back
    /// first, so closing from a full screen still parks it.
    pub fn close(&mut self, pane: &str) -> bool {
        if self.expanded.as_deref() == Some(pane) {
            self.expanded = None;
        }
        let Some(tree) = self.tree.clone() else {
            return false;
        };
        if !tree.holds(pane) {
            return false;
        }
        self.tree = remove(tree, pane);
        self.auto = false;
        if !self.overflow.iter().any(|parked| parked == pane) {
            self.overflow.push(pane.to_string());
        }
        true
    }

    /// Brings a parked pane back, beside `target` on `zone`, or back into an
    /// arrangement of its own when nothing names a target.
    pub fn show(&mut self, pane: &str, target: Option<&str>, zone: DropZone, area: Rect) -> bool {
        if self.tree.as_ref().is_some_and(|tree| tree.holds(pane)) {
            return self.drag(pane, target, zone);
        }
        let target = match target {
            Some(target) if target != pane => target,
            _ => {
                // Nothing to sit beside: the auto grid, with the pane back in
                // it.
                let mut panes = self.panes();
                if !panes.iter().any(|placed| placed == pane) {
                    panes.push(pane.to_string());
                }
                self.overflow.retain(|parked| parked != pane);
                self.tree = auto_tree(&panes, area);
                return true;
            }
        };
        let Some(tree) = self.tree.clone() else {
            self.overflow.retain(|parked| parked != pane);
            self.tree = Some(Node::leaf(pane));
            return true;
        };
        let Ok(tree) = insert(tree, target, pane.to_string(), zone) else {
            return false;
        };
        self.tree = Some(normalise(tree));
        self.auto = false;
        self.overflow.retain(|parked| parked != pane);
        true
    }

    /// Moves a placed pane to a drop zone on another pane, or trades places
    /// with it in the middle. Dropping a pane on itself does nothing.
    pub fn drag(&mut self, pane: &str, target: Option<&str>, zone: DropZone) -> bool {
        let Some(target) = target else {
            return false;
        };
        if pane == target {
            return false;
        }
        let Some(tree) = self.tree.clone() else {
            return false;
        };
        if !tree.holds(pane) || !tree.holds(target) {
            return false;
        }
        if zone == DropZone::Center {
            return self.swap(pane, target);
        }
        // A pane that is on the other side of the target moves out first, so
        // the target keeps the space the split gives it.
        let Ok(without) = take(tree, pane) else {
            return false;
        };
        let Ok(moved) = insert(without, target, pane.to_string(), zone) else {
            return false;
        };
        self.tree = Some(normalise(moved));
        self.auto = false;
        true
    }

    /// Trades two placed panes' places, leaving every split where it is.
    pub fn swap(&mut self, a: &str, b: &str) -> bool {
        let Some(tree) = self.tree.clone() else {
            return false;
        };
        if a == b || !tree.holds(a) || !tree.holds(b) {
            return false;
        }
        self.tree = Some(rename(tree, a, b));
        true
    }

    /// Stands one pane over the whole area. The arrangement behind it is not
    /// touched, so [`Layout::restore`] gives it back exactly.
    pub fn expand(&mut self, pane: &str) -> bool {
        let placed = self.tree.as_ref().is_some_and(|tree| tree.holds(pane))
            || self.overflow.iter().any(|parked| parked == pane);
        if !placed {
            return false;
        }
        self.expanded = Some(pane.to_string());
        true
    }

    pub fn restore(&mut self) -> bool {
        self.expanded.take().is_some()
    }

    /// Re-arranges everything the person has not parked: back to the grid the
    /// area asks for, as a run starts.
    pub fn rearrange(&mut self, area: Rect) {
        let panes = self.panes();
        self.tree = auto_tree(&panes, area);
        self.auto = true;
        self.expanded = None;
    }

    /// Sets the ratio of the split between two panes, keeping both sides at or
    /// above what they need. `before` is the pane on the first side of the cut
    /// and `after` the one on the second, as a [divider](Divider) names them.
    pub fn set_ratio_between(&mut self, before: &str, after: &str, ratio: f32, area: Rect) -> bool {
        let Some((low, high)) = self.bounds_between(before, after, area) else {
            return false;
        };
        let clamped = if low <= high {
            ratio.clamp(low, high)
        } else {
            ratio.clamp(RATIO_STEP, 1. - RATIO_STEP)
        };
        fn set(node: &mut Node, before: &str, after: &str, ratio: f32) -> bool {
            let Node::Split {
                ratio: kept,
                first,
                second,
                ..
            } = node
            else {
                return false;
            };
            if last_leaf(first) == before && first_leaf(second) == after {
                *kept = ratio;
                return true;
            }
            set(first, before, after, ratio) || set(second, before, after, ratio)
        }
        let Some(tree) = self.tree.as_mut() else {
            return false;
        };
        self.auto = false;
        set(tree, before, after, clamped)
    }

    /// The ratio the split between two panes is at, for a drag to start from.
    pub fn ratio_between(&self, before: &str, after: &str) -> Option<f32> {
        fn find(node: &Node, before: &str, after: &str) -> Option<f32> {
            let Node::Split {
                ratio,
                first,
                second,
                ..
            } = node
            else {
                return None;
            };
            if last_leaf(first) == before && first_leaf(second) == after {
                return Some(*ratio);
            }
            find(first, before, after).or_else(|| find(second, before, after))
        }
        find(self.tree.as_ref()?, before, after)
    }

    /// How far the split between two panes may be dragged: the share its first
    /// side needs, and the share that leaves its second side room.
    fn bounds_between(&self, before: &str, after: &str, area: Rect) -> Option<(f32, f32)> {
        fn find(node: &Node, before: &str, after: &str, area: Rect) -> Option<(f32, f32)> {
            let Node::Split {
                dir,
                ratio,
                first,
                second,
            } = node
            else {
                return None;
            };
            if last_leaf(first) == before && first_leaf(second) == after {
                let avail = if dir.is_row() {
                    area.w - GAP
                } else {
                    area.h - GAP
                };
                if avail <= 1. {
                    return None;
                }
                let low = (first.min_extent(*dir) / avail).clamp(RATIO_STEP, 1. - RATIO_STEP);
                let high =
                    (1. - second.min_extent(*dir) / avail).clamp(RATIO_STEP, 1. - RATIO_STEP);
                return Some((low, high));
            }
            let (here, there) = split_rects(area, *dir, *ratio);
            find(first, before, after, here).or_else(|| find(second, before, after, there))
        }
        find(self.tree.as_ref()?, before, after, area)
    }

    /// The layout as JSON: everything needed to put the person's arrangement
    /// back, per thread, with no file written here.
    pub fn to_json(&self) -> Value {
        json!({
            "tree": self.tree.as_ref().map(node_json),
            "overflow": self.overflow,
            "expanded": self.expanded,
            "auto": self.auto,
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let tree = match value.get("tree") {
            Some(Value::Null) | None => None,
            Some(tree) => Some(node_from_json(tree)?),
        };
        let overflow = value
            .get("overflow")
            .and_then(Value::as_array)
            .map(|panes| {
                panes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let expanded = value
            .get("expanded")
            .and_then(Value::as_str)
            .map(str::to_string);
        let auto = value.get("auto").and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            tree,
            overflow,
            expanded,
            auto,
        })
    }
}

fn node_json(node: &Node) -> Value {
    match node {
        Node::Leaf(pane) => json!({ "pane": pane }),
        Node::Split {
            dir,
            ratio,
            first,
            second,
        } => json!({
            "dir": if dir.is_row() { "row" } else { "col" },
            "ratio": ratio,
            "first": node_json(first),
            "second": node_json(second),
        }),
    }
}

fn node_from_json(value: &Value) -> Option<Node> {
    if let Some(pane) = value.get("pane").and_then(Value::as_str) {
        return Some(Node::leaf(pane));
    }
    let dir = match value.get("dir").and_then(Value::as_str)? {
        "row" => Dir::Row,
        "col" => Dir::Col,
        _ => return None,
    };
    let ratio = value.get("ratio").and_then(Value::as_f64)? as f32;
    let first = node_from_json(value.get("first")?)?;
    let second = node_from_json(value.get("second")?)?;
    Some(Node::split(dir, ratio, first, second))
}

/// The two rects a split hands its children.
fn split_rects(area: Rect, dir: Dir, ratio: f32) -> (Rect, Rect) {
    let ratio = ratio.clamp(0., 1.);
    if dir.is_row() {
        let avail = (area.w - GAP).max(0.);
        let first = avail * ratio;
        (
            Rect::new(area.x, area.y, first, area.h),
            Rect::new(area.x + first + GAP, area.y, avail - first, area.h),
        )
    } else {
        let avail = (area.h - GAP).max(0.);
        let first = avail * ratio;
        (
            Rect::new(area.x, area.y, area.w, first),
            Rect::new(area.x, area.y + first + GAP, area.w, avail - first),
        )
    }
}

/// Walks the tree onto the area, collecting the panes and the dividers
/// between them.
fn place(node: &Node, area: Rect, panes: &mut Vec<Placed>, dividers: &mut Vec<Divider>) {
    match node {
        Node::Leaf(pane) => panes.push((pane.clone(), area)),
        Node::Split {
            dir,
            ratio,
            first,
            second,
        } => {
            let (here, there) = split_rects(area, *dir, *ratio);
            let gap = if dir.is_row() {
                Rect::new(here.right(), area.y, GAP, area.h)
            } else {
                Rect::new(area.x, here.bottom(), area.w, GAP)
            };
            dividers.push(Divider {
                before: last_leaf(first).clone(),
                after: first_leaf(second).clone(),
                dir: *dir,
                rect: gap,
            });
            place(first, here, panes, dividers);
            place(second, there, panes, dividers);
        }
    }
}

/// The first pane of a subtree: the top-left one.
fn first_leaf(node: &Node) -> &Pane {
    match node {
        Node::Leaf(pane) => pane,
        Node::Split { first, .. } => first_leaf(first),
    }
}

/// The last pane of a subtree: the bottom-right one.
fn last_leaf(node: &Node) -> &Pane {
    match node {
        Node::Leaf(pane) => pane,
        Node::Split { second, .. } => last_leaf(second),
    }
}

/// The tree without `pane`, with a split that has lost a side replaced by the
/// side that is left.
fn remove(node: Node, pane: &str) -> Option<Node> {
    match node {
        Node::Leaf(leaf) => (leaf != pane).then_some(Node::Leaf(leaf)),
        Node::Split {
            dir,
            ratio,
            first,
            second,
        } => match (remove(*first, pane), remove(*second, pane)) {
            (Some(first), Some(second)) => Some(Node::Split {
                dir,
                ratio,
                first: Box::new(first),
                second: Box::new(second),
            }),
            (Some(only), None) | (None, Some(only)) => Some(only),
            (None, None) => None,
        },
    }
}

/// The tree without `pane`, which must have been in it.
fn take(node: Node, pane: &str) -> Result<Node, ()> {
    if !node.holds(pane) {
        return Err(());
    }
    remove(node, pane).ok_or(())
}

/// Puts `pane` beside `target`: the target's cell is cut in two along the
/// axis the zone names, and the target keeps one half.
fn insert(node: Node, target: &str, pane: Pane, zone: DropZone) -> Result<Node, ()> {
    match node {
        Node::Leaf(leaf) => {
            if leaf != target {
                return Err(());
            }
            let dir = Dir::of_zone(zone);
            let (first, second) = match zone {
                DropZone::Left | DropZone::Top | DropZone::Center => {
                    (Node::leaf(pane), Node::Leaf(leaf))
                }
                DropZone::Right | DropZone::Bottom => (Node::Leaf(leaf), Node::leaf(pane)),
            };
            Ok(Node::split(dir, 0.5, first, second))
        }
        Node::Split {
            dir,
            ratio,
            first,
            second,
        } => {
            if first.holds(target) {
                let first = insert(*first, target, pane, zone)?;
                Ok(Node::Split {
                    dir,
                    ratio,
                    first: Box::new(first),
                    second,
                })
            } else {
                let second = insert(*second, target, pane, zone)?;
                Ok(Node::Split {
                    dir,
                    ratio,
                    first,
                    second: Box::new(second),
                })
            }
        }
    }
}

/// A chain of same-direction splits, flattened: what a drop leaves behind is
/// `Row[Row[dropped, target], other]`, and an equal `Row[dropped, target,
/// other]` is what keeps all three usable.
enum Plan {
    Leaf(Pane),
    Run(Dir, Vec<Plan>),
}

fn plan_of(node: &Node) -> Plan {
    let Node::Split {
        dir, first, second, ..
    } = node
    else {
        let Node::Leaf(pane) = node else {
            unreachable!();
        };
        return Plan::Leaf(pane.clone());
    };
    let mut items = Vec::new();
    for child in [first, second] {
        match plan_of(child) {
            Plan::Run(child_dir, inner) if child_dir == *dir => items.extend(inner),
            other => items.push(other),
        }
    }
    Plan::Run(*dir, items)
}

fn build_plan(plan: &Plan) -> Node {
    match plan {
        Plan::Leaf(pane) => Node::leaf(pane),
        Plan::Run(dir, items) => build_run(items, *dir),
    }
}

fn build_run(items: &[Plan], dir: Dir) -> Node {
    if items.len() == 1 {
        return build_plan(&items[0]);
    }
    Node::split(
        dir,
        1. / items.len() as f32,
        build_plan(&items[0]),
        build_run(&items[1..], dir),
    )
}

/// Every chain of one direction shares its room equally.
fn normalise(node: Node) -> Node {
    build_plan(&plan_of(&node))
}

/// The tree with the leaf holding `a` holding `b` and the other way round.
fn rename(node: Node, a: &str, b: &str) -> Node {
    match node {
        Node::Leaf(leaf) if leaf == a => Node::Leaf(b.to_string()),
        Node::Leaf(leaf) if leaf == b => Node::Leaf(a.to_string()),
        Node::Leaf(leaf) => Node::Leaf(leaf),
        Node::Split {
            dir,
            ratio,
            first,
            second,
        } => Node::Split {
            dir,
            ratio,
            first: Box::new(rename(*first, a, b)),
            second: Box::new(rename(*second, a, b)),
        },
    }
}

/// How many columns and rows a run of `count` panes takes at `area`: the grid
/// with no empty cell it can take (2×2 for 4, three columns for 6), the cell
/// closest to a comfortable shape winning a tie, and only when nothing fits,
/// the grid that wastes the least room.
pub fn grid(count: usize, area: Rect) -> (usize, usize) {
    if count <= 1 {
        return (count.max(1), 1);
    }
    let mut best: Option<(usize, usize, f32)> = None;
    let mut fallback: Option<(usize, usize, f32)> = None;
    for cols in 1..=count {
        let rows = count.div_ceil(cols);
        // A row that is short by a cell still reads as a grid; a row that is
        // half empty does not.
        let empty = cols * rows - count;
        if empty > cols / 2 {
            continue;
        }
        let cell_w = (area.w - GAP * (cols - 1) as f32).max(0.) / cols as f32;
        let cell_h = (area.h - GAP * (rows - 1) as f32).max(0.) / rows as f32;
        let fits = cell_w + 0.01 >= MIN_W && cell_h + 0.01 >= MIN_H;
        let shape = (cell_w / cell_h.max(1.) - 1.4).abs();
        // A cell nearest 1.4:1 first, and an empty cell costs about as much
        // as a cell a third away from that shape: three panes read better as
        // a 2 × 2 with one free cell than as one row of three narrow columns.
        // Equal scores keep the fewer columns, so a tie never wanders.
        let score = empty as f32 * 0.3 + shape;
        if fits {
            if best.is_none_or(|(_, _, kept)| score < kept) {
                best = Some((cols, rows, score));
            }
        } else {
            let room = (cell_w / MIN_W).min(cell_h / MIN_H);
            if fallback.is_none_or(|(_, _, kept)| room > kept) {
                fallback = Some((cols, rows, room));
            }
        }
    }
    match (best, fallback) {
        (Some((cols, rows, _)), _) => (cols, rows),
        (None, Some((cols, rows, _))) => (cols, rows),
        (None, None) => (1, count),
    }
}

/// The grid an untouched run starts in at `area`.
pub fn auto_tree(panes: &[Pane], area: Rect) -> Option<Node> {
    if panes.is_empty() {
        return None;
    }
    let (cols, _) = grid(panes.len(), area);
    let rows: Vec<&[Pane]> = panes.chunks(cols.max(1)).collect();
    Some(stack(&rows, Dir::Col))
}

fn stack(rows: &[&[Pane]], dir: Dir) -> Node {
    if rows.len() == 1 {
        return line(rows[0], flip(dir));
    }
    // Every row keeps the same share: the first takes 1/n of the extent, the
    // rest share what is left the same way.
    Node::split(
        dir,
        1. / rows.len() as f32,
        line(rows[0], flip(dir)),
        stack(&rows[1..], dir),
    )
}

fn line(panes: &[Pane], dir: Dir) -> Node {
    if panes.len() == 1 {
        return Node::leaf(panes[0].clone());
    }
    Node::split(
        dir,
        1. / panes.len() as f32,
        Node::leaf(panes[0].clone()),
        line(&panes[1..], dir),
    )
}

fn flip(dir: Dir) -> Dir {
    match dir {
        Dir::Row => Dir::Col,
        Dir::Col => Dir::Row,
    }
}

/// Which zone of `rect` a point lands in: one of the four sides when the
/// pointer is within `band` of it (a share of the side, 0 to 0.5), the middle
/// otherwise.
pub fn zone_at(rect: Rect, at: (f32, f32), band: f32) -> DropZone {
    let rx = ((at.0 - rect.x) / rect.w.max(1.)).clamp(0., 1.);
    let ry = ((at.1 - rect.y) / rect.h.max(1.)).clamp(0., 1.);
    let edges = [rx, 1. - rx, ry, 1. - ry];
    let nearest = edges
        .iter()
        .copied()
        .fold(f32::INFINITY, |least, edge| least.min(edge));
    if nearest > band.clamp(0., 0.5) {
        return DropZone::Center;
    }
    match edges.iter().position(|edge| *edge == nearest) {
        Some(0) => DropZone::Left,
        Some(1) => DropZone::Right,
        Some(2) => DropZone::Top,
        _ => DropZone::Bottom,
    }
}
