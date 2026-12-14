//! Moxen Board overlays and modals (design v3):
//! - App Switcher popover (`Moxen Agent` ↔ `Moxen Board`, `⌘B`)
//! - New Run sheet with unified `Model Effort ▾` chip and two-pane Model +
//!   Effort picker wired to `board.run.assign` (`LOCAL-102`)
//! - Create / Edit Issue modal wired to `board.issue.create` / `update`
//! - Mark Done confirmation modal

use moxen_agent_data::{
    board::{
        AssignBoardRun, BoardProject, BoardRunKind, BoardSnapshot, BoardStage, CreateBoardIssue,
        UpdateBoardIssue,
    },
    catalog::{OptionValue, Selection},
};
use moxen_ui::{
    Palette, Theme, controls, icons as ui_icons,
    tokens::{Elevation, radius, type_},
};
use rune::{Color, El, ScrollSpec, col, el, icon, row, text, text_input};

use super::{AppMode, CreateIssueModal, NewRunModal, icons};
use crate::{MOD, look, state::State};

/// Model choice row rendered inside the New Run two-pane picker.
#[derive(Clone, Debug)]
struct PickerModel {
    instance: String,
    provider_kind: String,
    group: String,
    slug: String,
    name: String,
    ctx: String,
    usage: String,
}

fn picker_models(s: &State) -> Vec<PickerModel> {
    if !s.source.server().preview() {
        let cat = s.pickers.catalog();
        let mut out = Vec::new();
        for provider in &cat.providers {
            let kind = look::provider_kind(&provider.driver).to_string();
            for model in provider.offerable_models(None) {
                out.push(PickerModel {
                    instance: provider.instance.clone(),
                    provider_kind: kind.clone(),
                    group: provider.name.clone(),
                    slug: model.slug.clone(),
                    name: model.name.clone(),
                    ctx: String::new(),
                    usage: String::new(),
                });
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![
        PickerModel {
            instance: "claudeAgent".into(),
            provider_kind: "claude".into(),
            group: "Claude Code".into(),
            slug: "claude-opus-5-5".into(),
            name: "Opus 5.5".into(),
            ctx: "1M".into(),
            usage: "5h 47% · wk 23%".into(),
        },
        PickerModel {
            instance: "claudeAgent".into(),
            provider_kind: "claude".into(),
            group: "Claude Code".into(),
            slug: "claude-sonnet-5-5".into(),
            name: "Sonnet 5.5".into(),
            ctx: "1M".into(),
            usage: "5h 47% · wk 23%".into(),
        },
        PickerModel {
            instance: "codex".into(),
            provider_kind: "codex".into(),
            group: "Codex".into(),
            slug: "gpt-6.3-astra".into(),
            name: "GPT-6.3 Astra".into(),
            ctx: "400k".into(),
            usage: "5h 18% · wk 41%".into(),
        },
        PickerModel {
            instance: "antigravity".into(),
            provider_kind: "antigravity".into(),
            group: "Antigravity".into(),
            slug: "gemini-4-neon".into(),
            name: "Gemini 4 Neon".into(),
            ctx: "1M".into(),
            usage: "5h 12% · wk 19%".into(),
        },
        PickerModel {
            instance: "vibe".into(),
            provider_kind: "vibe".into(),
            group: "Mistral Vibe".into(),
            slug: "mistral-large-4".into(),
            name: "Mistral Large 4".into(),
            ctx: "256k".into(),
            usage: "mo 31%".into(),
        },
        PickerModel {
            instance: "opencode/go".into(),
            provider_kind: "opencode".into(),
            group: "OpenCode Go".into(),
            slug: "deepseek-v4.1-flash".into(),
            name: "DeepSeek V4.1 Flash".into(),
            ctx: "128k".into(),
            usage: "mo 14%".into(),
        },
    ]
}

fn find_project<'a>(
    snap: &'a BoardSnapshot,
    project_id: &str,
) -> Option<(usize, &'a BoardProject)> {
    snap.projects
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == project_id)
}

/// App Switcher popover (`app-switcher-dark.png`), shared by Agent & Board.
pub fn app_switcher_overlay(s: &State, theme: Theme, leading: f32) -> Option<El> {
    if !s.app_switcher_open {
        return None;
    }
    let t = theme.palette();
    let is_agent = s.app_mode == AppMode::Agent;
    let is_board = s.app_mode == AppMode::Board;

    let item = |key: &str,
                mark: El,
                title: &str,
                subtitle: &str,
                active: bool,
                shortcut: Option<String>| {
        let mut r = row()
            .w_full()
            .px(10.)
            .py(9.)
            .gap(10.)
            .items_center()
            .child(mark)
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(1.)
                    .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
                    .child(text(subtitle).font(type_::SMALL).color(t.ink_3)),
            );
        if active {
            r = r.child(icon(&ui_icons::CHECK, 14.).color(t.ink_1));
        } else if let Some(sc) = shortcut {
            r = r.child(text(sc).font(type_::SMALL).color(t.ink_3));
        }
        controls::button(r, key, title, t)
            .radius(radius::MD)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .checked(active)
    };

    let x = (crate::toggle_x(leading) + 28. + 6.).max(40.);
    let panel = Elevation::Float.apply(
        col()
            .key("app-switcher-popover")
            .w(244.)
            .padding(6.)
            .gap(2.)
            .radius(radius::LG)
            .fill(t.surface_float)
            .border(1., t.line_2)
            .child(
                item(
                    "switch-to-agent",
                    icons::agent_mark(16., t),
                    "Moxen Agent",
                    "Threads & live runs",
                    is_agent,
                    Some(format!("{MOD}B")),
                )
                .on_press(|s: &mut State| {
                    s.app_mode = AppMode::Agent;
                    s.app_switcher_open = false;
                }),
            )
            .child(
                item(
                    "switch-to-board",
                    icons::board_mark(16., t),
                    "Moxen Board",
                    "Issues, runs & your turn",
                    is_board,
                    Some(format!("{MOD}B")),
                )
                .on_press(|s: &mut State| {
                    s.app_mode = AppMode::Board;
                    s.app_switcher_open = false;
                    s.source.server_mut().refresh_board();
                }),
            ),
        theme,
    );

    Some(
        el().key("app-switcher-overlay")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                el().key("app-switcher-scrim")
                    .label("Dismiss")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .on_press(|s: &mut State| s.app_switcher_open = false),
            )
            .child(panel.absolute(x, crate::TITLEBAR + 2.)),
    )
}

/// New Run sheet (`new-run-dark.png` & `new-run-picker-dark.png`).
pub fn new_run_overlay(s: &State, snap: &BoardSnapshot, theme: Theme) -> Option<El> {
    let modal = s.board.new_run.as_ref()?;
    let t = theme.palette();
    let issue = snap.issues.iter().find(|i| i.key == modal.issue_key);
    let issue_title = issue.map(|i| i.title.as_str()).unwrap_or("");
    let project_badge = issue
        .and_then(|i| find_project(snap, &i.project_id))
        .map(|(idx, p)| icons::project_tile(p, idx, 16., t));

    // Issue header strip.
    let mut top = row()
        .w_full()
        .px(16.)
        .pt(14.)
        .pb(10.)
        .gap(8.)
        .items_center();
    if let Some(badge) = project_badge {
        top = top.child(badge);
    }
    top = top
        .child(text(&modal.issue_key).font(type_::CODE_UI).color(t.ink_3))
        .child(
            text(issue_title)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate()
                .grow(1.)
                .min_w(0.),
        )
        .child(
            controls::button(
                row().size(24., 24.).center(),
                "board-new-run-close",
                "Close",
                t,
            )
            .child(icon(&ui_icons::CLOSE, 13.).color(t.ink_3))
            .on_press(|s: &mut State| s.board.new_run = None),
        );

    // Control chips row: `Build ▾`, unified `[mark] Opus 5.5 High ▾`, `Mac · local ▾`.
    let provider_kind = look::provider_kind(
        modal
            .model_instance
            .split('/')
            .next()
            .unwrap_or(&modal.model_instance),
    );
    let controls_row = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            controls::button(
                row().h(28.).px(9.).gap(5.).items_center(),
                "board-run-kind-chip",
                "Run kind",
                t,
            )
            .radius(radius::SM)
            .fill(t.overlay_hover)
            .child(text(modal.kind.label()).font(type_::SMALL).color(t.ink_1))
            .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3))
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.kind = m.kind.next();
                }
            }),
        )
        .child(
            controls::button(
                row().h(28.).px(9.).gap(6.).items_center(),
                "board-run-model-chip",
                "Select model and effort",
                t,
            )
            .radius(radius::SM)
            .fill(if modal.picker_open {
                t.overlay_selected
            } else {
                t.overlay_hover
            })
            .border(
                1.,
                if modal.picker_open {
                    t.line_2
                } else {
                    Color::TRANSPARENT
                },
            )
            .child(look::provider_tile(provider_kind, t, 13.))
            .child(text(&modal.model_name).font(type_::SMALL).color(t.ink_1))
            .child(text(&modal.effort).font(type_::SMALL).color(t.effort))
            .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3))
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.picker_open = !m.picker_open;
                }
            }),
        )
        .child(el().grow(1.))
        .child(
            controls::button(
                row().h(28.).px(9.).gap(5.).items_center(),
                "board-run-checkout-chip",
                "Toggle local or worktree checkout",
                t,
            )
            .radius(radius::SM)
            .fill(t.overlay_hover)
            .child(icon(&ui_icons::LAPTOP, 12.).color(t.ink_3))
            .child(
                text(format!("Mac · {}", modal.checkout))
                    .font(type_::SMALL)
                    .color(t.ink_2),
            )
            .child(icon(&ui_icons::DOWN, 11.).color(t.ink_3))
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.checkout = if m.checkout == "local" {
                        "worktree".into()
                    } else {
                        "local".into()
                    };
                }
            }),
        );

    let mut composer_card = col()
        .w_full()
        .padding(12.)
        .gap(10.)
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(controls_row);

    if modal.picker_open {
        composer_card = composer_card.child(two_pane_model_picker(s, modal, t));
    } else {
        let placeholder = format!(
            "Optional steering note for this run (or press {MOD}↵ to start straight from {})...",
            modal.issue_key
        );
        composer_card = composer_card
            .child(
                row().w_full().min_h(52.).px(4.).py(4.).child(
                    text_input(&modal.note, type_::UI)
                        .key("board-new-run-note")
                        .label("Steering note")
                        .placeholder(&placeholder, t.ink_3)
                        .caret(t.ink_1, t.accent_soft)
                        .w_full()
                        .on_edit(|s: &mut State| {
                            &mut s.board.new_run.as_mut().expect("new_run open").note
                        })
                        .on_submit(|s: &mut State, _| submit_new_run(s)),
                ),
            )
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(icon(&icons::SHIELD, 12.).color(t.ink_3))
                    .child(
                        text(format!(
                            "{} · untrusted input · 5h 47% · wk 23%",
                            modal.issue_key
                        ))
                        .font(type_::MICRO)
                        .color(t.ink_3)
                        .grow(1.)
                        .truncate(),
                    )
                    .child(
                        controls::button(
                            row().h(30.).px(10.).center(),
                            "board-new-run-draft",
                            "Save draft",
                            t,
                        )
                        .child(text("Save draft").font(type_::SMALL).color(t.ink_2))
                        .on_press(|s: &mut State| {
                            s.board.new_run = None;
                            s.notice = Some(crate::state::Notice::info("Saved run draft.".into()));
                        }),
                    )
                    .child(
                        controls::button(
                            row().h(30.).px(14.).gap(6.).center(),
                            "board-new-run-start",
                            "Start run",
                            t,
                        )
                        .fill(t.surface_inverse)
                        .hover_fill(t.surface_inverse.alpha(0.9))
                        .child(
                            text("Start run")
                                .font(type_::UI_MEDIUM)
                                .color(t.ink_inverse),
                        )
                        .child(
                            text(format!("{MOD}↵"))
                                .font(type_::MICRO)
                                .color(t.ink_inverse.alpha(0.7)),
                        )
                        .on_press(|s: &mut State| submit_new_run(s)),
                    ),
            );
    }

    // 1-click suggested presets footer (`✦ Suggested: Fix findings · Opus 5.5 High`, `Second review · Gemini 4 Neon High`).
    let preset_chip = |key: &str,
                       provider: &str,
                       label: &str,
                       kind: BoardRunKind,
                       instance: &'static str,
                       slug: &'static str,
                       name: &'static str,
                       effort: &'static str| {
        controls::button(row().h(26.).px(10.).gap(6.).items_center(), key, label, t)
            .radius(radius::FULL)
            .fill(t.surface_raised)
            .border(1., t.line_1)
            .child(look::provider_tile(provider, t, 12.))
            .child(text(label).font(type_::SMALL).color(t.ink_2))
            .on_press(move |s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.kind = kind;
                    m.model_instance = instance.into();
                    m.model_id = slug.into();
                    m.model_name = name.into();
                    m.effort = effort.into();
                    m.picker_open = false;
                }
                submit_new_run(s);
            })
    };

    let mut sheet = col()
        .key("board-new-run-sheet")
        .w(584.)
        .radius(radius::XL)
        .fill(t.surface_float)
        .border(1., t.line_2)
        .child(top)
        .child(col().w_full().px(14.).pb(12.).child(composer_card));

    if !modal.picker_open {
        sheet = sheet.child(
            row()
                .w_full()
                .px(16.)
                .py(10.)
                .gap(8.)
                .items_center()
                .border_sides([1., 0., 0., 0.], t.line_1)
                .child(icon(&ui_icons::SPARK, 12.).color(t.ink_3))
                .child(text("Suggested:").font(type_::SMALL).color(t.ink_3))
                .child(preset_chip(
                    "board-preset-fix",
                    "claude",
                    "Fix findings · Opus 5.5 High",
                    BoardRunKind::Fix,
                    "claudeAgent",
                    "claude-opus-5-5",
                    "Opus 5.5",
                    "High",
                ))
                .child(preset_chip(
                    "board-preset-review",
                    "antigravity",
                    "Second review · Gemini 4 Neon High",
                    BoardRunKind::Review,
                    "antigravity",
                    "gemini-4-neon",
                    "Gemini 4 Neon",
                    "High",
                )),
        );
    }

    let sheet = Elevation::Modal.apply(sheet, theme);

    Some(
        el().key("board-new-run-overlay")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                el().key("board-new-run-scrim")
                    .label("Dismiss")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .fill(t.scrim)
                    .on_press(|s: &mut State| s.board.new_run = None),
            )
            .child(col().w_full().h_full().center().child(sheet)),
    )
}

fn two_pane_model_picker(s: &State, modal: &NewRunModal, t: Palette) -> El {
    let all_models = picker_models(s);
    let q = modal.picker_query.text.trim().to_ascii_lowercase();

    // Unique provider groups in display order.
    let mut groups: Vec<(String, String, usize)> = Vec::new();
    for m in &all_models {
        if let Some(entry) = groups.iter_mut().find(|(g, _, _)| g == &m.group) {
            entry.2 += 1;
        } else {
            groups.push((m.group.clone(), m.provider_kind.clone(), 1));
        }
    }

    // Left provider rail.
    let all_active = modal.picker_provider.is_none();
    let mut left_rail = col()
        .w(152.)
        .padding(6.)
        .gap(2.)
        .border_sides([0., 1., 0., 0.], t.line_1)
        .child(
            controls::button(
                row().w_full().h(30.).px(8.).gap(8.).items_center(),
                "board-picker-prov-all",
                "All providers",
                t,
            )
            .radius(radius::SM)
            .fill(if all_active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .child(icon(&icons::GRID, 13.).color(t.ink_2))
            .child(
                text("All")
                    .font(type_::SMALL)
                    .color(if all_active { t.ink_1 } else { t.ink_2 })
                    .grow(1.),
            )
            .child(
                text(all_models.len().to_string())
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_3),
            )
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.picker_provider = None;
                }
            }),
        );
    for (group_name, kind, count) in &groups {
        let active = modal.picker_provider.as_deref() == Some(group_name.as_str());
        let g = group_name.clone();
        left_rail = left_rail.child(
            controls::button(
                row().w_full().h(30.).px(8.).gap(8.).items_center(),
                &format!("board-picker-prov-{group_name}"),
                group_name,
                t,
            )
            .radius(radius::SM)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .child(look::provider_tile(kind, t, 13.))
            .child(
                text(group_name)
                    .font(type_::SMALL)
                    .color(if active { t.ink_1 } else { t.ink_2 })
                    .truncate()
                    .grow(1.)
                    .min_w(0.),
            )
            .child(
                text(count.to_string())
                    .font(type_::MICRO.features("'tnum' 1"))
                    .color(t.ink_3),
            )
            .on_press(move |s: &mut State| {
                if let Some(m) = s.board.new_run.as_mut() {
                    m.picker_provider = Some(g.clone());
                }
            }),
        );
    }

    // Right grouped model list.
    let mut right_list = col()
        .grow(1.)
        .min_w(0.)
        .h(284.)
        .padding(8.)
        .gap(4.)
        .scroll(ScrollSpec::default());

    for (group_name, _, _) in &groups {
        if modal
            .picker_provider
            .as_deref()
            .is_some_and(|wanted| wanted != group_name)
        {
            continue;
        }
        let matching: Vec<&PickerModel> = all_models
            .iter()
            .filter(|m| &m.group == group_name)
            .filter(|m| {
                q.is_empty()
                    || m.name.to_ascii_lowercase().contains(&q)
                    || m.slug.to_ascii_lowercase().contains(&q)
                    || m.group.to_ascii_lowercase().contains(&q)
            })
            .collect();
        if matching.is_empty() {
            continue;
        }
        let usage = matching
            .first()
            .map(|m| m.usage.as_str())
            .unwrap_or_default();
        right_list = right_list.child(
            row()
                .w_full()
                .px(8.)
                .pt(6.)
                .pb(2.)
                .items_center()
                .child(text(group_name).font(type_::MICRO).color(t.ink_3).grow(1.))
                .child(
                    text(usage)
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
        );
        for m in matching {
            let chosen = modal.model_instance == m.instance && modal.model_id == m.slug;
            let inst = m.instance.clone();
            let slug = m.slug.clone();
            let name = m.name.clone();
            let mut r = row()
                .w_full()
                .h(30.)
                .px(8.)
                .gap(8.)
                .items_center()
                .child(look::provider_tile(&m.provider_kind, t, 13.))
                .child(
                    text(&m.name)
                        .font(type_::SMALL)
                        .color(t.ink_1)
                        .truncate()
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    text(&m.ctx)
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                );
            if chosen {
                r = r.child(icon(&ui_icons::CHECK, 12.).color(t.ink_1));
            }
            right_list = right_list.child(
                controls::button(r, &format!("board-picker-model-{}", m.slug), &m.name, t)
                    .radius(radius::SM)
                    .fill(if chosen {
                        t.overlay_selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .on_press(move |s: &mut State| {
                        if let Some(nm) = s.board.new_run.as_mut() {
                            nm.model_instance = inst.clone();
                            nm.model_id = slug.clone();
                            nm.model_name = name.clone();
                        }
                    }),
            );
        }
    }

    // Bottom Effort segmented selector (`Low | Medium | High | Max | Persistent`).
    let mut effort_bar = row()
        .w_full()
        .h(38.)
        .px(12.)
        .gap(6.)
        .items_center()
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(text("Effort").font(type_::SMALL).color(t.ink_3).grow(1.));
    for level in ["Low", "Medium", "High", "Max", "Persistent"] {
        let active = modal.effort.eq_ignore_ascii_case(level);
        effort_bar = effort_bar.child(
            controls::button(
                row().h(24.).px(9.).center(),
                &format!("board-picker-effort-{level}"),
                level,
                t,
            )
            .radius(radius::SM)
            .fill(if active {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .border(1., if active { t.line_2 } else { Color::TRANSPARENT })
            .child(
                text(level)
                    .font(type_::SMALL)
                    .color(if active { t.ink_1 } else { t.ink_3 }),
            )
            .on_press(move |s: &mut State| {
                if let Some(nm) = s.board.new_run.as_mut() {
                    nm.effort = level.into();
                    nm.picker_open = false;
                }
            }),
        );
    }

    col()
        .key("board-model-picker")
        .w_full()
        .radius(radius::MD)
        .fill(t.surface_sunk)
        .border(1., t.line_2)
        .child(
            row()
                .w_full()
                .h(36.)
                .px(10.)
                .gap(8.)
                .items_center()
                .border_sides([0., 0., 1., 0.], t.line_1)
                .child(icon(&ui_icons::SEARCH, 13.).color(t.ink_3))
                .child(
                    text_input(&modal.picker_query, type_::SMALL)
                        .key("board-picker-search")
                        .label("Search models")
                        .placeholder("Search models", t.ink_3)
                        .caret(t.ink_1, t.accent_soft)
                        .grow(1.)
                        .min_w(0.)
                        .on_edit(|s: &mut State| {
                            &mut s.board.new_run.as_mut().expect("new_run open").picker_query
                        }),
                ),
        )
        .child(row().w_full().child(left_rail).child(right_list))
        .child(effort_bar)
}

fn submit_new_run(s: &mut State) {
    let Some(modal) = s.board.new_run.take() else {
        return;
    };
    let eff_wire = modal.effort.to_ascii_lowercase();
    let options = if eff_wire.is_empty() {
        vec![]
    } else {
        vec![
            (
                "reasoningEffort".into(),
                OptionValue::Text(eff_wire.clone()),
            ),
            ("effort".into(), OptionValue::Text(eff_wire.clone())),
        ]
    };
    let req = AssignBoardRun {
        issue: modal.issue_key.clone(),
        kind: modal.kind,
        model_selection: Selection {
            instance: modal.model_instance,
            model: modal.model_id,
            options,
        },
        model_name: Some(modal.model_name.clone()),
        effort: Some(modal.effort),
        interaction_mode: if modal.kind == BoardRunKind::Review {
            Some("review".into())
        } else {
            None
        },
        runtime_mode: None,
        note: (!modal.note.text.trim().is_empty()).then(|| modal.note.text.trim().to_string()),
        project_id: None,
        checkout: modal.checkout,
    };
    s.source.server_mut().board_assign_run(req);
    s.notice = Some(crate::state::Notice::info(format!(
        "Started {} run on {} with {}.",
        modal.kind.label().to_ascii_lowercase(),
        modal.issue_key,
        modal.model_name
    )));
}

/// Create / Edit Issue modal wired to `board.issue.create` and `board.issue.update`.
pub fn create_issue_overlay(s: &State, snap: &BoardSnapshot, theme: Theme) -> Option<El> {
    let modal = s.board.create_issue.as_ref()?;
    let t = theme.palette();
    let editing = modal.editing_key.is_some();
    let heading = if let Some(key) = &modal.editing_key {
        format!("Edit {key}")
    } else if let Some(parent) = &modal.parent_key {
        format!("New sub-issue of {parent}")
    } else {
        "New issue".into()
    };

    let project_label = modal
        .project_key
        .as_deref()
        .or_else(|| snap.projects.first().map(|p| p.key.as_str()))
        .unwrap_or("MXN")
        .to_string();
    let project_keys: Vec<String> = snap.projects.iter().map(|p| p.key.clone()).collect();

    let can_save = !modal.title.text.trim().is_empty();

    let mut controls_bar = row().w_full().gap(6.).items_center().wrap();
    if !editing && modal.parent_key.is_none() && !project_keys.is_empty() {
        let keys_cycle = project_keys.clone();
        controls_bar = controls_bar.child(
            controls::button(
                row().h(26.).px(9.).gap(5.).items_center(),
                "board-create-project",
                "Project",
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(text(project_label).font(type_::CODE_UI).color(t.ink_1))
            .on_press(move |s: &mut State| {
                if let Some(m) = s.board.create_issue.as_mut() {
                    let cur = m
                        .project_key
                        .as_deref()
                        .and_then(|k| keys_cycle.iter().position(|c| c == k))
                        .unwrap_or(0);
                    let next = (cur + 1) % keys_cycle.len();
                    m.project_key = Some(keys_cycle[next].clone());
                }
            }),
        );
    }
    controls_bar = controls_bar
        .child(
            controls::button(
                row().h(26.).px(9.).gap(5.).items_center(),
                "board-create-priority",
                "Priority",
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(icons::priority_glyph(modal.priority, t))
            .child(
                text(modal.priority.label())
                    .font(type_::SMALL)
                    .color(t.ink_1),
            )
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.create_issue.as_mut() {
                    m.priority = m.priority.next();
                }
            }),
        )
        .child(
            controls::button(
                row().h(26.).px(9.).gap(5.).items_center(),
                "board-create-estimate",
                "Estimate",
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(
                text(format!("Size {}", modal.estimate.label()))
                    .font(type_::SMALL)
                    .color(t.ink_1),
            )
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.create_issue.as_mut() {
                    m.estimate = m.estimate.next();
                }
            }),
        )
        .child(
            controls::button(
                row().h(26.).px(9.).gap(5.).items_center(),
                "board-create-type",
                "Type",
                t,
            )
            .fill(t.overlay_hover)
            .border(1., t.line_1)
            .child(
                text(modal.issue_type.label())
                    .font(type_::SMALL)
                    .color(t.ink_1),
            )
            .on_press(|s: &mut State| {
                if let Some(m) = s.board.create_issue.as_mut() {
                    m.issue_type = m.issue_type.next();
                }
            }),
        );

    let card = Elevation::Modal.apply(
        col()
            .key("board-create-issue-modal")
            .w(540.)
            .padding(18.)
            .gap(12.)
            .radius(radius::XL)
            .fill(t.surface_float)
            .border(1., t.line_2)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .child(text(heading).font(type_::TITLE).color(t.ink_1).grow(1.))
                    .child(
                        controls::button(
                            row().size(24., 24.).center(),
                            "board-create-close",
                            "Close",
                            t,
                        )
                        .child(icon(&ui_icons::CLOSE, 13.).color(t.ink_3))
                        .on_press(|s: &mut State| s.board.create_issue = None),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .px(10.)
                    .py(8.)
                    .radius(radius::MD)
                    .fill(t.surface_sunk)
                    .border(1., t.line_1)
                    .child(
                        text_input(&modal.title, type_::UI_MEDIUM)
                            .key("board-create-title")
                            .label("Issue title")
                            .placeholder("area: short description of what it does", t.ink_3)
                            .caret(t.ink_1, t.accent_soft)
                            .w_full()
                            .on_edit(|s: &mut State| {
                                &mut s.board.create_issue.as_mut().expect("create modal").title
                            }),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .min_h(72.)
                    .px(10.)
                    .py(8.)
                    .radius(radius::MD)
                    .fill(t.surface_sunk)
                    .border(1., t.line_1)
                    .child(
                        text_input(&modal.description, type_::SMALL)
                            .key("board-create-desc")
                            .label("Description")
                            .placeholder("Describe the problem and design...", t.ink_3)
                            .caret(t.ink_1, t.accent_soft)
                            .w_full()
                            .on_edit(|s: &mut State| {
                                &mut s
                                    .board
                                    .create_issue
                                    .as_mut()
                                    .expect("create modal")
                                    .description
                            }),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .px(10.)
                    .py(6.)
                    .radius(radius::MD)
                    .fill(t.surface_sunk)
                    .border(1., t.line_1)
                    .child(
                        text_input(&modal.areas, type_::SMALL)
                            .key("board-create-areas")
                            .label("Areas")
                            .placeholder(
                                "Area labels (comma separated, e.g. Core, Desktop)",
                                t.ink_3,
                            )
                            .caret(t.ink_1, t.accent_soft)
                            .w_full()
                            .on_edit(|s: &mut State| {
                                &mut s.board.create_issue.as_mut().expect("create modal").areas
                            }),
                    ),
            )
            .child(controls_bar)
            .child(
                row()
                    .w_full()
                    .pt(6.)
                    .justify_end()
                    .gap(8.)
                    .child(
                        controls::button(
                            row().h(30.).px(12.).center(),
                            "board-create-cancel",
                            "Cancel",
                            t,
                        )
                        .child(text("Cancel").font(type_::UI).color(t.ink_2))
                        .on_press(|s: &mut State| s.board.create_issue = None),
                    )
                    .child(
                        controls::button(
                            row().h(30.).px(14.).center(),
                            "board-create-submit",
                            if editing {
                                "Save changes"
                            } else {
                                "Create issue"
                            },
                            t,
                        )
                        .fill(if can_save {
                            t.surface_inverse
                        } else {
                            t.overlay_hover
                        })
                        .child(
                            text(if editing {
                                "Save changes"
                            } else {
                                "Create issue"
                            })
                            .font(type_::UI_MEDIUM)
                            .color(if can_save {
                                t.ink_inverse
                            } else {
                                t.ink_3
                            }),
                        )
                        .on_press(|s: &mut State| submit_issue_modal(s)),
                    ),
            ),
        theme,
    );

    Some(
        el().key("board-create-issue-overlay")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                el().key("board-create-scrim")
                    .label("Dismiss")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .fill(t.scrim)
                    .on_press(|s: &mut State| s.board.create_issue = None),
            )
            .child(col().w_full().h_full().center().child(card)),
    )
}

fn submit_issue_modal(s: &mut State) {
    let Some(modal) = s.board.create_issue.as_ref() else {
        return;
    };
    let title = modal.title.text.trim().to_string();
    if title.is_empty() {
        return;
    }
    let modal: CreateIssueModal = s.board.create_issue.take().expect("modal");
    let areas: Vec<String> = modal
        .areas
        .text
        .split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect();
    if let Some(key) = modal.editing_key {
        s.source.server_mut().board_update_issue(UpdateBoardIssue {
            issue: key,
            title: Some(title),
            description: Some(modal.description.text.clone()),
            priority: Some(modal.priority),
            estimate: Some(modal.estimate),
            issue_type: Some(modal.issue_type),
            areas: Some(areas),
            owner: None,
            expected_version: modal.expected_version,
        });
    } else {
        let project = modal.project_key.or_else(|| {
            s.source
                .server()
                .board_snapshot()
                .projects
                .first()
                .map(|p| p.key.clone())
        });
        s.source.server_mut().board_create_issue(CreateBoardIssue {
            project,
            parent: modal.parent_key,
            title,
            description: (!modal.description.text.trim().is_empty())
                .then(|| modal.description.text.clone()),
            priority: modal.priority,
            estimate: modal.estimate,
            issue_type: modal.issue_type,
            areas,
            stage: modal.stage,
        });
    }
}

/// Explicit confirmation guard before moving an issue to `Done`.
pub fn confirm_done_overlay(s: &State, theme: Theme) -> Option<El> {
    let key = s.board.confirm_done.as_ref()?.clone();
    let t = theme.palette();
    let confirm_key = key.clone();
    let card = Elevation::Modal.apply(
        col()
            .key("board-confirm-done-modal")
            .w(400.)
            .padding(18.)
            .gap(12.)
            .radius(radius::XL)
            .fill(t.surface_float)
            .border(1., t.line_2)
            .child(
                row()
                    .items_center()
                    .gap(8.)
                    .child(icons::stage_glyph(BoardStage::Done, 16., t))
                    .child(
                        text(format!("Mark {key} as Done?"))
                            .font(type_::TITLE)
                            .color(t.ink_1),
                    ),
            )
            .child(
                text("Done closes the issue and moves it out of active views. You can reopen it from Closed at any time.")
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .w_full()
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.)
                    .child(
                        controls::button(
                            row().h(30.).px(12.).center(),
                            "board-confirm-done-cancel",
                            "Cancel",
                            t,
                        )
                        .child(text("Cancel").font(type_::UI).color(t.ink_2))
                        .on_press(|s: &mut State| s.board.confirm_done = None),
                    )
                    .child(
                        controls::button(
                            row().h(30.).px(14.).center(),
                            "board-confirm-done-yes",
                            "Mark Done",
                            t,
                        )
                        .fill(t.surface_inverse)
                        .child(text("Mark Done").font(type_::UI_MEDIUM).color(t.ink_inverse))
                        .on_press(move |s: &mut State| {
                            s.board.confirm_done = None;
                            s.source.server_mut().board_move_issue(
                                &confirm_key,
                                BoardStage::Done,
                                None,
                                None,
                            );
                        }),
                    ),
            ),
        theme,
    );

    Some(
        el().key("board-confirm-done-overlay")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                el().key("board-confirm-done-scrim")
                    .label("Dismiss")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .fill(t.scrim)
                    .on_press(|s: &mut State| s.board.confirm_done = None),
            )
            .child(col().w_full().h_full().center().child(card)),
    )
}
