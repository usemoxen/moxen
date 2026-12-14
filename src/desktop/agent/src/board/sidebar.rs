//! Moxen Board sidebar (design v3): Agent's top-left switcher and compact
//! search/compose/filter toolbar, Linear-style calm nav (`Your turn`,
//! `Reviews`, `Issues`, collapsible sentence-case `Views` and `Projects` with
//! Local/Remote tag), and Agent's `Closed` / `Settings` + theme + `Stats` footer.

use moxen_agent_data::board::{BoardIssueType, BoardPriority, BoardSnapshot, BoardStage};
use moxen_ui::{
    Palette, Theme, controls, icons as ui_icons,
    tokens::{radius, type_},
};
use rune::{Color, El, Icon, ScrollSpec, Spring, col, el, icon, row, text, text_input};

use super::{BoardSection, icons};
use crate::{MOD, TITLEBAR, state::State, stats_view};

pub const BOARD_SIDEBAR_W: f32 = 252.;

fn nav_row(
    key: &str,
    label: &str,
    glyph: &'static Icon,
    count: Option<usize>,
    amber_badge: bool,
    active: bool,
    t: Palette,
) -> El {
    let ink = if active { t.ink_1 } else { t.ink_2 };
    let mut item = controls::button(
        row().w_full().h(30.).px(9.).gap(8.).items_center(),
        key,
        label,
        t,
    )
    .radius(radius::SM)
    .fill(if active {
        t.overlay_selected
    } else {
        Color::TRANSPARENT
    })
    .checked(active)
    .child(icon(glyph, 14.).color(if active { t.ink_1 } else { t.ink_3 }))
    .child(
        text(label)
            .font(if active { type_::UI_MEDIUM } else { type_::UI })
            .color(ink)
            .truncate()
            .grow(1.)
            .min_w(0.),
    );
    if let Some(n) = count
        && n > 0
    {
        if amber_badge {
            item = item.child(
                row()
                    .h(18.)
                    .min_w(18.)
                    .px(5.)
                    .center()
                    .radius(radius::FULL)
                    .fill(t.state_wait_soft)
                    .child(
                        text(n.to_string())
                            .font(type_::MICRO.features("'tnum' 1"))
                            .color(t.state_wait_ink),
                    ),
            );
        } else {
            item = item.child(
                text(n.to_string())
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
            );
        }
    }
    item
}

fn section_header(
    key: &str,
    label: &str,
    open: bool,
    right_tag: Option<&str>,
    t: Palette,
    on_toggle: impl Fn(&mut State) + 'static,
) -> El {
    let mut header = controls::button(
        row().w_full().h(26.).px(9.).gap(5.).items_center(),
        key,
        label,
        t,
    )
    .radius(radius::SM)
    .expanded(open)
    .child(text(label).font(type_::SMALL).color(t.ink_3))
    .child(
        icon(
            if open {
                &ui_icons::DOWN
            } else {
                &ui_icons::RIGHT
            },
            10.,
        )
        .color(t.ink_3),
    )
    .child(el().grow(1.));
    if let Some(tag) = right_tag {
        header = header.child(text(tag).font(type_::MICRO).color(t.ink_3));
    }
    header.on_press(on_toggle)
}

pub fn view(s: &State, snap: &BoardSnapshot, theme: Theme, leading: f32) -> El {
    let t = theme.palette();

    let turn_count = snap.turn.len();
    let reviews_count = snap
        .issues
        .iter()
        .filter(|i| i.stage == BoardStage::InReview)
        .count();
    let open_issues_count = snap.issues.iter().filter(|i| !i.stage.is_closed()).count();
    let running_count = snap
        .issues
        .iter()
        .filter(|i| !i.stage.is_closed() && i.active_run.is_some())
        .count();
    let unassigned_count = snap
        .issues
        .iter()
        .filter(|i| i.stage == BoardStage::Open && i.active_run.is_none())
        .count();
    let open_bugs_count = snap
        .issues
        .iter()
        .filter(|i| !i.stage.is_closed() && i.issue_type == BoardIssueType::Bug)
        .count();
    let closed_count = snap.issues.iter().filter(|i| i.stage.is_closed()).count();

    let machine_tag = if s.source.server().paired_name().is_some() {
        "Remote"
    } else {
        "Local"
    };

    // Top-left header row with the `[board_mark] moxen Board ▾` app switcher.
    let top_bar = row()
        .key("board-sidebar-chrome")
        .w_full()
        .h(TITLEBAR)
        .pl(crate::toggle_x(leading) + 28. + 2.)
        .pr(6.)
        .items_center()
        .window_drag()
        .child(
            controls::button(
                row().h(28.).px(5.).gap(5.).items_center(),
                "app-switcher",
                "Switch app",
                t,
            )
            .radius(radius::SM)
            .fill(if s.app_switcher_open {
                t.overlay_hover
            } else {
                Color::TRANSPARENT
            })
            .expanded(s.app_switcher_open)
            .child(icons::board_mark(14., t))
            .child(text("moxen").font(type_::UI_MEDIUM).color(t.ink_1))
            .child(text("Board").font(type_::UI).color(t.ink_2))
            .child(icon(&ui_icons::DOWN, 10.).color(t.ink_3))
            .on_press(|s: &mut State| s.app_switcher_open = !s.app_switcher_open),
        );

    // Compact search / compose / filter toolbar matching Agent's top_actions bar.
    let filtering = s.board.filter_priority.is_some() || s.board.filter_type.is_some();
    let search_bar = row()
        .key("board-sidebar-actions")
        .w_full()
        .px(10.)
        .pt(2.)
        .pb(8.)
        .gap(4.)
        .items_center()
        .child(
            row()
                .h(30.)
                .px(8.)
                .gap(6.)
                .items_center()
                .grow(1.)
                .min_w(0.)
                .radius(radius::SM)
                .fill(t.surface_sunk.alpha(0.5))
                .border(1., t.line_1)
                .child(icon(&ui_icons::SEARCH, 13.).color(t.ink_3))
                .child(
                    text_input(&s.board.search, type_::SMALL)
                        .key("board-search")
                        .label("Search issues")
                        .placeholder("Search", t.ink_3)
                        .caret(t.ink_1, t.accent_soft)
                        .grow(1.)
                        .min_w(0.)
                        .on_edit(|s: &mut State| &mut s.board.search),
                )
                .child(
                    text(format!("{MOD}K"))
                        .font(type_::MICRO)
                        .color(t.ink_3.alpha(0.75)),
                ),
        )
        .child(
            controls::icon_button("board-new-issue", "New issue", &ui_icons::EDIT, t, true)
                .on_press(|s: &mut State| s.board.open_create_issue(None, None)),
        )
        .child(
            controls::button(
                row().size(28., 28.).center(),
                "board-filter-toggle",
                "Filter issues",
                t,
            )
            .radius(radius::SM)
            .fill(if filtering || s.board.filter_open {
                t.accent_soft
            } else {
                Color::TRANSPARENT
            })
            .child(icon(&ui_icons::FILTER, 14.).color(if filtering {
                t.accent_ink
            } else {
                t.ink_2
            }))
            .on_press(|s: &mut State| s.board.filter_open = !s.board.filter_open),
        );

    let mut scroll_body = col()
        .key("board-sidebar-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(8.)
        .pb(12.)
        .gap(2.)
        .scroll(ScrollSpec::default())
        .motion(Spring::NONE);

    // Optional compact filter strip inside sidebar when funnel is open.
    if s.board.filter_open || filtering {
        let mut filter_box = col()
            .key("board-filter-strip")
            .w_full()
            .padding(8.)
            .mb(6.)
            .gap(6.)
            .radius(radius::MD)
            .fill(t.surface_raised)
            .border(1., t.line_1);
        let mut p_row = row().w_full().gap(4.).wrap();
        for prio in BoardPriority::ALL {
            let active = s.board.filter_priority == Some(prio);
            p_row = p_row.child(
                controls::button(
                    row().h(22.).px(7.).items_center(),
                    &format!("board-filter-prio-{}", prio.wire()),
                    prio.label(),
                    t,
                )
                .radius(radius::FULL)
                .fill(if active {
                    t.accent_soft
                } else {
                    t.overlay_hover
                })
                .child(text(prio.label()).font(type_::MICRO).color(if active {
                    t.accent_ink
                } else {
                    t.ink_2
                }))
                .on_press(move |s: &mut State| {
                    s.board.filter_priority = if active { None } else { Some(prio) };
                }),
            );
        }
        let mut t_row = row().w_full().gap(4.).wrap();
        for kind in BoardIssueType::ALL {
            let active = s.board.filter_type == Some(kind);
            t_row = t_row.child(
                controls::button(
                    row().h(22.).px(7.).items_center(),
                    &format!("board-filter-type-{}", kind.wire()),
                    kind.label(),
                    t,
                )
                .radius(radius::FULL)
                .fill(if active {
                    t.accent_soft
                } else {
                    t.overlay_hover
                })
                .child(text(kind.label()).font(type_::MICRO).color(if active {
                    t.accent_ink
                } else {
                    t.ink_2
                }))
                .on_press(move |s: &mut State| {
                    s.board.filter_type = if active { None } else { Some(kind) };
                }),
            );
        }
        filter_box = filter_box.child(p_row).child(t_row);
        if filtering {
            filter_box = filter_box.child(
                controls::button(
                    row().h(22.).px(6.).items_center(),
                    "board-filter-clear",
                    "Clear filters",
                    t,
                )
                .child(text("Clear filters").font(type_::MICRO).color(t.accent_ink))
                .on_press(|s: &mut State| {
                    s.board.filter_priority = None;
                    s.board.filter_type = None;
                }),
            );
        }
        scroll_body = scroll_body.child(filter_box);
    }

    // Primary nav group.
    let active_section = &s.board.section;
    let on_page = s.board.open_page.is_some();
    scroll_body = scroll_body
        .child(
            nav_row(
                "board-nav-turn",
                "Your turn",
                &icons::INBOX,
                Some(turn_count),
                true,
                !on_page && *active_section == BoardSection::YourTurn,
                t,
            )
            .on_press(|s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::YourTurn;
            }),
        )
        .child(
            nav_row(
                "board-nav-reviews",
                "Reviews",
                &icons::REVIEWS,
                Some(reviews_count),
                false,
                !on_page && *active_section == BoardSection::Reviews,
                t,
            )
            .on_press(|s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::Reviews;
            }),
        )
        .child(
            nav_row(
                "board-nav-issues",
                "Issues",
                &icons::ISSUES,
                Some(open_issues_count),
                false,
                !on_page && *active_section == BoardSection::Issues,
                t,
            )
            .on_press(|s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::Issues;
            }),
        );

    // Collapsible sentence-case `Views ▾`.
    scroll_body = scroll_body.child(el().h(10.)).child(section_header(
        "board-section-views",
        "Views",
        s.board.views_open,
        None,
        t,
        |s: &mut State| s.board.views_open = !s.board.views_open,
    ));
    if s.board.views_open {
        scroll_body = scroll_body
            .child(
                nav_row(
                    "board-view-running",
                    "Running",
                    &icons::PLAY,
                    Some(running_count),
                    false,
                    !on_page && *active_section == BoardSection::ViewRunning,
                    t,
                )
                .on_press(|s: &mut State| {
                    s.board.open_page = None;
                    s.board.section = BoardSection::ViewRunning;
                }),
            )
            .child(
                nav_row(
                    "board-view-unassigned",
                    "Unassigned",
                    &icons::UNASSIGNED,
                    Some(unassigned_count),
                    false,
                    !on_page && *active_section == BoardSection::ViewUnassigned,
                    t,
                )
                .on_press(|s: &mut State| {
                    s.board.open_page = None;
                    s.board.section = BoardSection::ViewUnassigned;
                }),
            )
            .child(
                nav_row(
                    "board-view-bugs",
                    "Open bugs",
                    &icons::BUG,
                    Some(open_bugs_count),
                    false,
                    !on_page && *active_section == BoardSection::ViewOpenBugs,
                    t,
                )
                .on_press(|s: &mut State| {
                    s.board.open_page = None;
                    s.board.section = BoardSection::ViewOpenBugs;
                }),
            );
    }

    // Collapsible sentence-case `Projects ▾` with Local/Remote tag.
    scroll_body = scroll_body.child(el().h(10.)).child(section_header(
        "board-section-projects",
        "Projects",
        s.board.projects_open,
        Some(machine_tag),
        t,
        |s: &mut State| s.board.projects_open = !s.board.projects_open,
    ));
    if s.board.projects_open {
        for (idx, project) in snap.projects.iter().enumerate() {
            let count = snap
                .issues
                .iter()
                .filter(|i| !i.stage.is_closed() && i.project_id == project.id)
                .count();
            let active = !on_page
                && matches!(active_section, BoardSection::Project(id) if id == &project.id);
            let pid = project.id.clone();
            let mut item = controls::button(
                row().w_full().h(30.).px(9.).gap(8.).items_center(),
                &format!("board-project-{}", project.key),
                &project.name,
                t,
            )
            .radius(radius::SM)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .checked(active)
            .child(icons::project_tile(project, idx, 16., t))
            .child(
                text(&project.name)
                    .font(if active { type_::UI_MEDIUM } else { type_::UI })
                    .color(if active { t.ink_1 } else { t.ink_2 })
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            );
            if count > 0 {
                item = item.child(
                    text(count.to_string())
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_3),
                );
            }
            scroll_body = scroll_body.child(item.on_press(move |s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::Project(pid.clone());
            }));
        }
    }

    // Footer: Closed row + Settings / Theme toggle / Stats row.
    let closed_active = !on_page && *active_section == BoardSection::Closed;
    let footer = col()
        .key("board-sidebar-footer")
        .w_full()
        .px(8.)
        .pt(6.)
        .pb(8.)
        .gap(4.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(
            controls::button(
                row().w_full().h(30.).px(9.).gap(8.).items_center(),
                "board-nav-closed",
                "Closed issues",
                t,
            )
            .radius(radius::SM)
            .fill(if closed_active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .child(icon(&ui_icons::ARCHIVE, 14.).color(t.ink_3))
            .child(
                text("Closed")
                    .font(type_::UI)
                    .color(if closed_active { t.ink_1 } else { t.ink_2 })
                    .grow(1.),
            )
            .child(
                text(format!(
                    "{closed_count} {}",
                    if closed_count == 1 { "issue" } else { "issues" }
                ))
                .font(type_::SMALL.features("'tnum' 1"))
                .color(t.ink_3),
            )
            .child(icon(&ui_icons::RIGHT, 11.).color(t.ink_3))
            .on_press(|s: &mut State| {
                s.board.open_page = None;
                s.board.section = BoardSection::Closed;
            }),
        )
        .child(
            row()
                .w_full()
                .h(30.)
                .items_center()
                .gap(4.)
                .child(
                    controls::button(
                        row()
                            .h(30.)
                            .px(9.)
                            .gap(8.)
                            .items_center()
                            .grow(1.)
                            .min_w(0.),
                        "board-settings",
                        "Settings",
                        t,
                    )
                    .radius(radius::SM)
                    .child(icon(&ui_icons::GEAR, 14.).color(t.ink_3))
                    .child(text("Settings").font(type_::UI).color(t.ink_2))
                    .on_press_tx(|s: &mut State, tx| {
                        s.settings.toggle(s.source.server_mut());
                        tx.focus_when_shown("settings-search", false);
                    }),
                )
                .child(
                    controls::icon_button(
                        "board-theme-toggle",
                        "Switch theme",
                        &ui_icons::THEME,
                        t,
                        true,
                    )
                    .on_press(move |s: &mut State| {
                        s.theme = Some(match theme {
                            Theme::Dark => Theme::Light,
                            Theme::Light => Theme::Dark,
                        });
                    }),
                )
                .child(
                    controls::icon_button("board-stats", "Stats", &ui_icons::CHART, t, true)
                        .on_press(stats_view::toggle),
                ),
        );

    col()
        .key("board-sidebar")
        .w(BOARD_SIDEBAR_W)
        .h_full()
        .motion(Spring::NONE)
        .fill(t.surface_sidebar)
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(top_bar)
        .child(search_bar)
        .child(scroll_body)
        .child(footer)
}
