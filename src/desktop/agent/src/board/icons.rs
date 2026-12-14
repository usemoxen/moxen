//! Moxen Board marks, stage glyphs, priority indicators, and deterministic
//! project tiles (reusing `moxen_ui::controls::project_badge` FNV-1a 3x3
//! Truchet weave by default, with custom icon + colour overrides).

use moxen_agent_data::board::{BoardPriority, BoardProject, BoardStage};
use moxen_ui::{
    Palette, controls,
    tokens::{radius, rgb, type_},
};
use rune::{Color, El, Icon, el, icon, row, text};

macro_rules! stroke_icon {
    ($name:ident, $body:literal) => {
        pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 24.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };
    };
}

/// Moxen Board mark: the signature wave ending in a vertical column bar.
pub static BOARD_MARK_WAVE: Icon = Icon {
    name: "BOARD_MARK_WAVE",
    view: 24.0,
    body: r#"<path d="M2 17V9a3 3 0 0 1 6 0v5a3 3 0 0 0 6 0v-1a3 3 0 0 1 3-3h2.5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Moxen Agent mark: the signature wave ending in the top-right cursor block.
pub static AGENT_MARK_WAVE: Icon = Icon {
    name: "AGENT_MARK_WAVE",
    view: 24.0,
    body: r#"<path d="M2 17V9a3 3 0 0 1 6 0v5a3 3 0 0 0 6 0V9a3 3 0 0 1 3-3h2.5" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

stroke_icon!(
    INBOX,
    r#"<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>"#
);
stroke_icon!(
    REVIEWS,
    r#"<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M13 6h3a2 2 0 0 1 2 2v7.5"/><path d="M6 8.5V19"/>"#
);
stroke_icon!(
    ISSUES,
    r#"<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="2.5"/>"#
);
stroke_icon!(PLAY, r#"<polygon points="6 4 20 12 6 20 6 4"/>"#);
stroke_icon!(
    UNASSIGNED,
    r#"<circle cx="12" cy="12" r="8.5" stroke-dasharray="3.5 3.5"/>"#
);
stroke_icon!(
    BUG,
    r#"<rect x="8" y="6" width="8" height="14" rx="4"/><path d="m19 7-3 2M5 7l3 2M19 19l-3-2M5 19l3-2M20 13h-4M4 13h4"/>"#
);
stroke_icon!(
    CHAT,
    r#"<path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"/>"#
);
stroke_icon!(LIST, r#"<path d="M4 6h16M4 12h16M4 18h16"/>"#);
stroke_icon!(
    KANBAN,
    r#"<rect x="3" y="4" width="5" height="16" rx="1"/><rect x="10" y="4" width="5" height="11" rx="1"/><rect x="17" y="4" width="4" height="14" rx="1"/>"#
);
stroke_icon!(
    FIELD,
    r#"<circle cx="5" cy="7" r="2"/><path d="M7 7h12"/><circle cx="13" cy="12" r="2"/><path d="M5 12h6M15 12h4"/><circle cx="18" cy="17" r="2"/><path d="M5 17h11"/>"#
);
stroke_icon!(
    INSPECTOR,
    r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M15 4v16"/>"#
);
stroke_icon!(ARROW_UP_RIGHT, r#"<path d="M7 17 17 7M8 7h9v9"/>"#);
stroke_icon!(
    SHIELD_CHECK,
    r#"<path d="M12 2 4 5v6c0 5 3.5 9 8 11 4.5-2 8-6 8-11V5l-8-3z"/><path d="m9 12 2 2 4-4"/>"#
);
stroke_icon!(
    SHIELD,
    r#"<path d="M12 2 4 5v6c0 5 3.5 9 8 11 4.5-2 8-6 8-11V5l-8-3z"/>"#
);
stroke_icon!(
    FILE_CODE,
    r#"<path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/>"#
);
stroke_icon!(
    GRID,
    r#"<rect x="3.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.5"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.5"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.5"/>"#
);

static STAGE_OPEN: Icon = Icon {
    name: "STAGE_OPEN",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-dasharray="2.5 2.5"/>"#,
};

static STAGE_PICKED: Icon = Icon {
    name: "STAGE_PICKED",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M8 2.5A5.5 5.5 0 0 1 13.5 8H8Z" fill="currentColor"/>"#,
};

static STAGE_REVIEW: Icon = Icon {
    name: "STAGE_REVIEW",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M8 2.5A5.5 5.5 0 1 1 8 13.5Z" fill="currentColor"/>"#,
};

static STAGE_CHECKED: Icon = Icon {
    name: "STAGE_CHECKED",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M8 2.5A5.5 5.5 0 1 1 2.5 8H8Z" fill="currentColor"/>"#,
};

static STAGE_DONE_CHECK: Icon = Icon {
    name: "STAGE_DONE_CHECK",
    view: 16.0,
    body: r#"<path d="m4.8 8.2 2.1 2.1 4.3-4.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static STAGE_CLOSED: Icon = Icon {
    name: "STAGE_CLOSED",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" fill="none" stroke="currentColor" stroke-width="1.5"/><path d="M5.5 8h5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

/// The Board brand mark: wave in `ink_1` with the accent vertical bar on the right.
pub fn board_mark(size: f32, t: Palette) -> El {
    let w = (size * 1.25).round();
    row()
        .size(w, size)
        .items_center()
        .child(icon(&BOARD_MARK_WAVE, size).color(t.ink_1))
        .child(
            el().size((size * 0.16).max(2.), (size * 0.54).max(7.))
                .radius(1.)
                .fill(t.accent)
                .absolute(w - (size * 0.24).max(3.), (size * 0.24).round()),
        )
}

/// The Agent brand mark: wave in `ink_1` with the accent cursor square at top-right.
pub fn agent_mark(size: f32, t: Palette) -> El {
    let w = (size * 1.25).round();
    row()
        .size(w, size)
        .items_center()
        .child(icon(&AGENT_MARK_WAVE, size).color(t.ink_1))
        .child(
            el().size((size * 0.24).max(3.), (size * 0.24).max(3.))
                .radius(0.5)
                .fill(t.accent)
                .absolute(w - (size * 0.28).max(3.5), (size * 0.16).round()),
        )
}

pub fn stage_color(stage: BoardStage, t: Palette) -> Color {
    match stage {
        BoardStage::Open => t.ink_3,
        BoardStage::PickedUp => t.state_wait,
        BoardStage::InReview => t.accent,
        BoardStage::Checked | BoardStage::Done => t.diff_add,
        BoardStage::Canceled | BoardStage::Duplicate => t.ink_3,
    }
}

pub fn stage_glyph(stage: BoardStage, size: f32, t: Palette) -> El {
    match stage {
        BoardStage::Open => icon(&STAGE_OPEN, size).color(t.ink_3),
        BoardStage::PickedUp => icon(&STAGE_PICKED, size).color(t.state_wait),
        BoardStage::InReview => icon(&STAGE_REVIEW, size).color(t.accent),
        BoardStage::Checked => icon(&STAGE_CHECKED, size).color(t.diff_add),
        BoardStage::Done => row()
            .size(size, size)
            .center()
            .radius(radius::FULL)
            .fill(t.diff_add)
            .child(icon(&STAGE_DONE_CHECK, size * 0.85).color(t.ink_inverse)),
        BoardStage::Canceled | BoardStage::Duplicate => icon(&STAGE_CLOSED, size).color(t.ink_3),
    }
}

pub fn priority_glyph(priority: BoardPriority, t: Palette) -> El {
    if priority == BoardPriority::Urgent {
        return row()
            .size(14., 14.)
            .center()
            .radius(3.5)
            .fill(t.state_fail)
            .child(text("!").font(type_::MICRO).color(t.ink_inverse));
    }
    let level = match priority {
        BoardPriority::High => 3,
        BoardPriority::Medium => 2,
        BoardPriority::Low => 1,
        BoardPriority::Urgent => 4,
    };
    let bar = |idx: u8, h: f32| {
        el().size(2.4, h)
            .radius(0.8)
            .fill(if idx <= level { t.ink_2 } else { t.line_2 })
    };
    row()
        .size(14., 14.)
        .items_end()
        .justify_center()
        .pb(2.)
        .gap(1.6)
        .child(bar(1, 4.))
        .child(bar(2, 7.))
        .child(bar(3, 10.))
}

fn parse_hex_color(hex: &str) -> Option<Color> {
    let stripped = hex.trim().strip_prefix('#')?;
    if stripped.len() != 6 {
        return None;
    }
    let val = u32::from_str_radix(stripped, 16).ok()?;
    Some(rgb(val))
}

pub fn project_palette_color(index: usize, project: &BoardProject, t: Palette) -> Color {
    if let Some(hex) = project.color.as_deref()
        && let Some(c) = parse_hex_color(hex)
    {
        return c;
    }
    let colors = [t.label_1, t.label_2, t.label_3, t.label_4, t.label_5];
    colors[index % colors.len()]
}

/// Deterministic project badge matching Moxen Agent's FNV-1a 3x3 Truchet weave
/// tile by default, or the project's custom icon + colour override when set.
pub fn project_tile(project: &BoardProject, index: usize, size: f32, t: Palette) -> El {
    let color = project_palette_color(index, project, t);
    if let Some(custom) = project.icon.as_deref() {
        let glyph = match custom {
            "chat" => &CHAT,
            "bug" => &BUG,
            "layers" => &moxen_ui::icons::LAYERS,
            _ => &CHAT,
        };
        let r = if size <= 14. { 3. } else { 3.5 };
        return row()
            .size(size, size)
            .center()
            .radius(r)
            .fill(color.alpha(0.18))
            .border(1., color.alpha(0.32))
            .child(icon(glyph, (size * 0.65).max(9.)).color(color));
    }
    // Use the linked Moxen project id (when present) or project name so the
    // FNV-1a weave matches Moxen Agent's badge for the same workspace.
    let seed = project
        .workspace_project_id
        .as_deref()
        .unwrap_or(&project.name);
    controls::project_badge(seed, size, color)
}
