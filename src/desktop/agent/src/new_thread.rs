use moxen_ui::{
    Palette, Theme, controls, icons,
    popover::{Item, Menu, Nav},
    tokens::{radius, type_},
};
use rune::{El, InlineAlign, InlineBox, ScrollSpec, TextEdit, col, el, icon, row, text};

use crate::{
    TITLEBAR, look, pickers,
    sidebar::project_color,
    state::{Picker, State},
    words,
};

fn sentence_chip(
    s: &State,
    theme: Theme,
    picker: Picker,
    label: &str,
    lead: &str,
    tail: &str,
    drawing: El,
) -> (InlineBox, El) {
    let t = theme.palette();
    let style = type_::GREETING;
    let chip = controls::button(
        row().items_center().h(42.).pl(8.).pr(10.).gap(8.),
        picker.key(),
        label,
        t,
    )
    .radius(radius::LG)
    .fill(t.surface_raised_2)
    .expanded(s.picker == Some(picker))
    .border_gradient(1., t.line_rim, t.line_1)
    .child(drawing)
    .child(text(label).font(style.lh(36.)).color(t.ink_1))
    .child(icon(&icons::DOWN, 16.).color(t.ink_3))
    .on_press(move |s: &mut State| s.toggle_picker(picker));
    let lead_width = rune::text::advance(lead, style);
    let tail_width = rune::text::advance(tail, style);
    let label_width = rune::text::advance(label, style);
    let drawing_width = if picker == Picker::Project && s.project.is_some() {
        28.
    } else {
        22.
    };
    let chip_width = (18. + 16. + 16. + label_width + drawing_width).ceil();
    let item = row()
        .items_center()
        .h(42.)
        .gap(0.)
        .child(
            text(lead)
                .w(lead_width.ceil() + 8.)
                .font(style.lh(36.))
                .color(t.ink_1),
        )
        .child(chip.w(chip_width))
        .child(
            text(tail)
                .w(tail_width.ceil() + 3.)
                .font(style.lh(36.))
                .color(t.ink_1),
        );
    (
        InlineBox::new(
            lead_width.ceil() + 8. + chip_width + tail_width.ceil() + 3.,
            42.,
        )
        .align(InlineAlign::TextCenter),
        item,
    )
}

fn headline(s: &State, theme: Theme, width: f32) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let project_idx = s.project.filter(|&i| i < snap.projects.len());
    let machine = snap
        .machines
        .get(s.machine)
        .map(String::as_str)
        .unwrap_or_else(|| words::this_machine());
    let (project_label, project_lead) = match project_idx {
        Some(idx) => {
            let name = snap.projects[idx].name.as_str();
            (
                name,
                controls::project_badge(name, 28., project_color(idx, t)),
            )
        }
        None => (
            words::own("no project", "sin proyecto"),
            icon(&icons::FOLDER, 22.).color(t.ink_3),
        ),
    };
    let selected_project = project_idx.and_then(|idx| snap.projects.get(idx));
    let show_environment = selected_project.is_some_and(|p| p.is_git_repo == Some(true));
    let mut clauses = vec![
        sentence_chip(
            s,
            theme,
            Picker::Project,
            project_label,
            "in",
            "",
            project_lead,
        ),
        sentence_chip(
            s,
            theme,
            Picker::Machine,
            machine,
            "on",
            if show_environment { "," } else { "." },
            icon(
                if s.machine == 0 {
                    &icons::LAPTOP
                } else {
                    &icons::SERVER
                },
                22.,
            )
            .color(t.ink_2),
        ),
    ];
    if show_environment {
        let repo_branch = selected_project.map(|p| p.branch.as_str()).unwrap_or("");
        let chosen_branch = s.branch.as_deref().unwrap_or(repo_branch);
        let is_worktree = s.environment == 1;
        let env_label = if is_worktree {
            if let Some(branch) = s
                .branch
                .as_deref()
                .filter(|b| !b.is_empty() && *b != repo_branch)
            {
                if moxen_agent_data::language::spanish() {
                    format!("worktree desde {branch}")
                } else {
                    format!("worktree from {branch}")
                }
            } else {
                crate::state::environments()[1].clone()
            }
        } else if !chosen_branch.is_empty() {
            if moxen_agent_data::language::spanish() {
                format!("la copia en {chosen_branch}")
            } else {
                format!("the checkout on {chosen_branch}")
            }
        } else {
            crate::state::environments()[0].clone()
        };
        let env_icon = if is_worktree {
            &icons::WORKTREE
        } else {
            &icons::GITBRANCH
        };
        clauses.push(sentence_chip(
            s,
            theme,
            Picker::Environment,
            &env_label,
            "in",
            ".",
            icon(env_icon, 22.).color(t.ink_2),
        ));
    }
    let mut wording = format!("{}{}\n", s.greeting, words::lets_start_a_thread());
    let mut used = 0.;
    let mut offsets = Vec::with_capacity(clauses.len());
    // Rune's inline boxes do not form break opportunities on a whitespace-only line.
    for (slot, _) in &clauses {
        if used > 0. && used + slot.width() > width {
            wording.push('\n');
            used = 0.;
        }
        offsets.push(wording.len());
        wording.push('\u{200b}');
        used += slot.width();
    }
    let mut line = text(wording)
        .key("greeting")
        .role("heading")
        .font(type_::GREETING)
        .color(t.ink_1)
        .w_full()
        .wrap_greedy();
    for (at, (slot, content)) in offsets.into_iter().zip(clauses) {
        line = line.inline(at, slot, content);
    }
    line
}

fn editor(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let pickers = &s.pickers;
    let mode_id = pickers.mode_id();
    let mode_ink = look::mode_ink(mode_id, t);
    let mode = controls::picker_chip(
        pickers::MODE_CHIP,
        &format!("{} · {}", words::mode_title(), words::mode(mode_id)),
        text(words::mode(mode_id))
            .font(type_::UI_MEDIUM)
            .color(mode_ink),
        t,
        pickers.open == Some(pickers::Kind::Mode),
    )
    .on_press(|s: &mut State| s.pickers.open(pickers::Kind::Mode));
    let model_ink = pickers.provider().map_or(t.ink_2, |provider| {
        look::provider_ink(&provider.driver, &provider.instance, t)
    });
    let effort_label = pickers.effort_label().unwrap_or_default();
    let model_aria = if effort_label.is_empty() {
        format!("{} · {}", words::model_title(), pickers.model_name())
    } else {
        format!(
            "{} · {} · {effort_label}",
            words::model_title(),
            pickers.model_name()
        )
    };
    let mut model = controls::button(
        row().h(26.).items_center().gap(6.).px(8.),
        pickers::MODEL_CHIP,
        &model_aria,
        t,
    )
    .fill(if pickers.open == Some(pickers::Kind::Model) {
        t.overlay_selected
    } else {
        rune::Color::TRANSPARENT
    })
    .hover_fill(t.overlay_hover)
    .expanded(pickers.open == Some(pickers::Kind::Model))
    .child(look::provider_tile(
        &pickers
            .provider()
            .map_or(String::new(), |provider| provider.driver.clone()),
        t,
        14.,
    ))
    .child(
        text(pickers.model_name())
            .font(type_::UI_MEDIUM)
            .color(model_ink),
    );
    if !effort_label.is_empty() {
        model = model.child(text(effort_label).font(type_::UI).color(t.effort));
    }
    let model = model
        .child(icon(&icons::DOWN, 12.).color(t.ink_3))
        .on_press(|s: &mut State| s.pickers.open(pickers::Kind::Model));
    let permission_id = pickers.permission_id();
    let access = controls::picker_chip(
        pickers::PERMISSION_CHIP,
        &format!(
            "{} · {}",
            words::permission_title(),
            words::runtime_name(permission_id)
        ),
        row()
            .items_center()
            .gap(6.)
            .child(icon(&icons::LOCK, 12.).color(t.ink_2))
            .child(
                text(words::runtime_name(permission_id))
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_2),
            ),
        t,
        pickers.open == Some(pickers::Kind::Permission),
    )
    .on_press(|s: &mut State| s.pickers.open(pickers::Kind::Permission));
    let header = row()
        .w_full()
        .items_center()
        .gap(4.)
        .child(mode)
        .child(model)
        .child(el().grow(1.))
        .child(access);
    let can_send = !s.edit.text.trim().is_empty() || !s.attachments.is_empty();
    let send = controls::button(row().size(30., 30.).center(), "send", "Send message", t)
        .radius(radius::FULL)
        .fill(if can_send {
            t.surface_inverse
        } else {
            t.overlay_selected
        })
        .hover_fill(t.surface_inverse)
        .press_fill(t.surface_inverse)
        .disabled(!can_send)
        .child(icon(&icons::SEND, 16.).color(if can_send {
            t.ink_inverse
        } else {
            t.ink_disabled
        }))
        .on_press_tx(State::send);
    let bar_icon = crate::pickers::Pickers::bar_icon;
    let attach = bar_icon("attach", words::attach(), &icons::ATTACH, t, true)
        .on_press_tx(State::attach_files);
    let actions = row()
        .w_full()
        .h(30.)
        .items_center()
        .gap(2.)
        .child(attach)
        .child(el().grow(1.))
        // Neither of these is connected: a press says so where it is drawn,
        // and the tooltip names the action it would be.
        .child(
            bar_icon("improve", words::improve(), &icons::SPARK, t, false)
                .help(words::improve_note()),
        )
        .child(
            bar_icon(
                "copy",
                words::copy_draft(),
                &icons::COPY,
                t,
                !s.edit.text.is_empty(),
            )
            .on_press_tx(|s: &mut State, tx| tx.copy(s.edit.text.clone())),
        )
        .child(
            bar_icon(
                "external",
                words::external_editor(),
                &icons::EXTERNAL,
                t,
                false,
            )
            .help(words::external_editor_note()),
        )
        .child(el().size(1., 14.).mx(4.).fill(t.line_2))
        .child(send);
    let files = crate::attachments_ui::strip(&s.attachments, &s.image_pills, theme);
    let card = controls::composer(
        &s.edit,
        theme,
        header,
        files,
        actions,
        |s: &mut State| &mut s.edit,
        State::send,
        |s: &mut State, content, _| s.paste_into_draft(content),
        |field| crate::attachments_ui::decorate_input(field, theme),
    )
    .on_drop_files(|s: &mut State, paths, _| s.attach(paths.iter().cloned()));
    let meter_label = |label| {
        text(label)
            .font(type_::SMALL.features("'tnum' 1"))
            .color(t.ink_3)
    };
    let context = row()
        .items_center()
        .gap(6.)
        .child(
            el().key("context-ring")
                .size(12., 12.)
                .radius(6.)
                .conic_gradient(
                    [0.5, 0.5],
                    0.,
                    [
                        (0., t.ink_2),
                        (0.31, t.ink_2),
                        (0.31, t.line_2),
                        (1., t.line_2),
                    ],
                )
                .cutout_circle([6., 6.], 3.2, 3.6),
        )
        .child(meter_label("31% · 310k/1M"));
    let mut wrap = col().w_full().gap(7.).child(card);
    // The plan usage and context reading is the fixtures' own: a live window
    // has none to draw here yet, and a made-up percentage beside a real
    // composer would be a lie.
    if s.source.server().preview() {
        wrap = wrap.child(
            row()
                .key("draft-usage")
                .w_full()
                .justify_end()
                .items_center()
                .px(8.)
                .gap(10.)
                .help("Mock plan usage and context")
                .child(meter_label("5h 47%"))
                .child(meter_label("wk 23%"))
                .child(el().size(1., 12.).fill(t.line_2))
                .child(context),
        );
    }
    if let Some(message) = &s.message {
        wrap = wrap.child(
            text(message)
                .font(type_::SMALL)
                .color(t.ink_2)
                .wrap()
                .role("status"),
        );
    }
    wrap
}

fn recent(s: &State, t: Palette, narrow: bool) -> El {
    let snap = s.source.snapshot();
    let project_idx = s.project.filter(|&i| i < snap.projects.len());
    let rows: Vec<_> = snap
        .threads
        .iter()
        .filter(|th| {
            th.parent.is_none() && !th.settled && project_idx.is_none_or(|idx| th.project == idx)
        })
        .take(3)
        .collect();
    if rows.is_empty() {
        return col().key("recent").w_full();
    }
    let head = match project_idx {
        Some(idx) => words::recent_in(&snap.projects[idx].name),
        None => words::own("Recent threads", "Hilos recientes").to_string(),
    };
    let mut list = col().key("recent").w_full().child(
        row()
            .h(32.)
            .items_start()
            .px(8.)
            .child(text(head).font(type_::SMALL).color(t.ink_3)),
    );
    for thread in rows {
        let id = thread.id.clone();
        let mut line = row()
            .w_full()
            .h(36.)
            .px(8.)
            .items_center()
            .gap(12.)
            .child(thread.status.glyph(14., t))
            .child(
                text(&thread.title)
                    .font(type_::UI)
                    .color(t.ink_1)
                    .grow(1.)
                    .shrink()
                    .truncate(),
            );
        if !narrow {
            line = line.child(
                text(&thread.detail)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .shrink()
                    .truncate(),
            );
        }
        line = line.child(
            row().w(30.).justify_end().child(
                text(&thread.age)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3),
            ),
        );
        list = list.child(
            controls::button(line, &format!("recent-{id}"), &thread.title, t)
                .on_press(move |s: &mut State| s.open_thread(&id)),
        );
    }
    list
}

pub fn view(s: &State, theme: Theme, width: f32, height: f32, reduced_motion: bool) -> El {
    let t = theme.palette();
    let content_width = (width - 64.).clamp(0., 672.);
    let top = (height * 0.145 - 3.).max(64.);
    let content = col()
        .key("hero-column")
        .w_full()
        .max_w(672.)
        .pt(top)
        .pb(32.)
        .child(moxen_ui::brand::agent_mark(32., t.ink_1, t.accent))
        .child(el().h(20.))
        .child(headline(s, theme, content_width))
        .child(el().h(42.))
        .child(editor(s, theme))
        .child(el().h(35.))
        .child(recent(s, t, content_width < 560.));
    col()
        .key("new-thread-content")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .child(
            rune::effect(moxen_backdrops::SLOT)
                .key("model-backdrop")
                .pin(Some(0.), Some(0.), Some(0.), Some(0.))
                .effect_data(moxen_backdrops::effect_data(
                    theme == Theme::Dark,
                    reduced_motion || s.still_backdrop,
                    s.backdrop
                        .or_else(|| moxen_backdrops::scene_for_model(&s.pickers.model_name())),
                )),
        )
        .child(
            col()
                .key("hero-scroll")
                .w_full()
                .h(height - TITLEBAR)
                .px(32.)
                .items_center()
                .scroll(ScrollSpec::default())
                .child(content),
        )
}

pub fn popup(s: &State, theme: Theme, picker: Picker) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let project_idx = s.project.filter(|&i| i < snap.projects.len());
    let selected_project = project_idx.and_then(|idx| snap.projects.get(idx));
    let repo_branch = selected_project.map(|p| p.branch.as_str()).unwrap_or("");
    let active_branch = s.branch.as_deref().unwrap_or(repo_branch);
    let query = s.picker_query.text.trim().to_lowercase();
    let (label, width, max_height): (&str, f32, f32) = match picker {
        Picker::Project => (words::own("Project", "Proyecto"), 288., 360.),
        Picker::Machine => (words::own("Machine", "Máquina"), 256., 320.),
        Picker::Environment => (words::own("Environment", "Entorno"), 324., 400.),
    };
    // The popup carries its own key beside the chip's, so a test (and the
    // focus code) can tell the open menu from the chip it anchored to.
    let mut menu = Menu::new(format!("{}-popup", picker.key()), label)
        .width(width)
        .max_height(max_height)
        .anchor(picker.key(), rune::Side::Bottom, rune::Align::Start, 8.)
        .cursor(
            s.menu_cursor,
            Nav::new(State::menu_cursor_of, State::set_menu_cursor),
        )
        .dismiss(|s: &mut State, _| {
            s.picker = None;
            s.picker_query = TextEdit::default();
        });
    match picker {
        Picker::Project => {
            menu = menu
                .search(
                    &s.picker_query,
                    |state: &mut State| &mut state.picker_query,
                    words::own("Search projects…", "Buscar proyectos…"),
                    |state: &mut State, _| state.menu_cursor = 0,
                )
                .escape(|state: &mut State, _| {
                    if !state.picker_query.text.is_empty() {
                        state.picker_query = TextEdit::default();
                        state.menu_cursor = 0;
                        return true;
                    }
                    false
                })
                .empty(
                    words::own("No matching projects", "Sin proyectos coincidentes"),
                    words::own("Try another name", "Prueba otro nombre"),
                );
            for (i, project) in snap.projects.iter().enumerate() {
                let matches = query.is_empty()
                    || project.name.to_lowercase().contains(&query)
                    || project.branch.to_lowercase().contains(&query);
                if !matches {
                    continue;
                }
                let mut item = Item::new(format!("choice-{i}"), project.name.clone())
                    .lead(controls::project_badge(
                        &project.name,
                        16.,
                        project_color(i, t),
                    ))
                    .checked(project_idx == Some(i))
                    .on_pick(move |s: &mut State, tx| s.pick(picker, i, tx));
                if project.is_git_repo == Some(true) && !project.branch.is_empty() {
                    item = item.meta(project.branch.clone());
                }
                menu = menu.item(item);
            }
            let scratch_label = words::own("No project (scratch)", "Sin proyecto (borrador)");
            let scratch_matches = query.is_empty()
                || scratch_label.to_lowercase().contains(&query)
                || "no project scratch isolated borrador".contains(&query);
            if scratch_matches {
                let scratch_idx = snap.projects.len();
                menu = menu.item(
                    Item::new(format!("choice-{scratch_idx}"), scratch_label)
                        .lead(icon(&icons::FOLDER, 15.).color(t.ink_3))
                        .description(words::own(
                            "Isolated scratch folder",
                            "Carpeta temporal aislada",
                        ))
                        .checked(project_idx.is_none())
                        .on_pick(move |s: &mut State, tx| s.pick(picker, scratch_idx, tx)),
                );
            }
        }
        Picker::Machine => {
            for (i, machine) in snap.machines.iter().enumerate() {
                let glyph = if i == 0 {
                    &icons::LAPTOP
                } else {
                    &icons::SERVER
                };
                menu = menu.item(
                    Item::new(format!("choice-{i}"), machine.clone())
                        .lead(icon(glyph, 15.).color(t.ink_2))
                        .checked(i == s.machine)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, i, tx)),
                );
            }
            menu = menu.item(
                Item::new(
                    "choice-remote-soon",
                    words::own("Remote machines", "Máquinas remotas"),
                )
                .lead(icon(&icons::SERVER, 15.).color(t.ink_3))
                .meta(words::own("Soon", "Próximamente"))
                .disabled(""),
            );
        }
        Picker::Environment => {
            let branches = selected_project
                .map(|p| p.branches.as_slice())
                .unwrap_or(&[]);
            if !branches.is_empty() {
                menu = menu
                    .search(
                        &s.picker_query,
                        |state: &mut State| &mut state.picker_query,
                        words::own("Search branches…", "Buscar ramas…"),
                        |state: &mut State, _| state.menu_cursor = 0,
                    )
                    .escape(|state: &mut State, _| {
                        if !state.picker_query.text.is_empty() {
                            state.picker_query = TextEdit::default();
                            state.menu_cursor = 0;
                            return true;
                        }
                        false
                    })
                    .empty(
                        words::own("No matching branches", "Sin ramas coincidentes"),
                        words::own("Try another branch name", "Prueba otro nombre de rama"),
                    );
            }
            if query.is_empty() {
                let wt_desc = if active_branch.is_empty() {
                    words::own("Isolated Git worktree", "Worktree de Git aislado").to_string()
                } else if moxen_agent_data::language::spanish() {
                    format!("Worktree aislado desde {active_branch}")
                } else {
                    format!("Isolated worktree from {active_branch}")
                };
                let checkout_desc = if active_branch.is_empty() {
                    words::own(
                        "Work in the main checkout",
                        "Trabajar en la copia principal",
                    )
                    .to_string()
                } else if moxen_agent_data::language::spanish() {
                    format!("Trabajar directamente en {active_branch}")
                } else {
                    format!("Work directly on {active_branch}")
                };
                menu = menu
                    .group(words::own("Environment", "Entorno"))
                    .item(
                        Item::new(
                            "choice-0",
                            words::own("The project checkout", "La copia del proyecto"),
                        )
                        .lead(icon(&icons::FOLDER, 15.).color(t.ink_2))
                        .description(checkout_desc)
                        .checked(s.environment == 0)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, 0, tx)),
                    )
                    .item(
                        Item::new(
                            "choice-1",
                            words::own("A new worktree", "Un nuevo worktree"),
                        )
                        .lead(icon(&icons::WORKTREE, 15.).color(t.ink_2))
                        .description(wt_desc)
                        .checked(s.environment == 1)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, 1, tx)),
                    );
            }
            let local_names: std::collections::HashSet<&str> = branches
                .iter()
                .filter(|b| !b.remote)
                .map(|b| b.name.as_str())
                .collect();
            let local_branches: Vec<_> = branches
                .iter()
                .filter(|b| {
                    !b.remote && (query.is_empty() || b.name.to_lowercase().contains(&query))
                })
                .collect();
            let remote_branches: Vec<_> = branches
                .iter()
                .filter(|b| {
                    if !b.remote {
                        return false;
                    }
                    let short = b
                        .name
                        .split_once('/')
                        .map(|(_, rest)| rest)
                        .unwrap_or(&b.name);
                    if local_names.contains(short) {
                        return false;
                    }
                    query.is_empty() || b.name.to_lowercase().contains(&query)
                })
                .collect();
            if !local_branches.is_empty() {
                let heading = if s.environment == 1 {
                    words::own("Base branch", "Rama base")
                } else {
                    words::own("Branches", "Ramas")
                };
                menu = menu.group(heading);
                for (i, branch) in local_branches.into_iter().enumerate() {
                    let name = branch.name.clone();
                    let mut item = Item::new(format!("branch-local-{i}"), name.clone())
                        .lead(icon(&icons::GITBRANCH, 14.).color(if branch.current {
                            t.ink_1
                        } else {
                            t.ink_3
                        }))
                        .checked(branch.name == active_branch)
                        .on_pick(move |s: &mut State, tx| s.pick_branch(name.clone(), tx));
                    if branch.current {
                        item = item.meta(words::own("current", "actual"));
                    }
                    menu = menu.item(item);
                }
            }
            if !remote_branches.is_empty() {
                menu = menu.group(words::own("Remote branches", "Ramas remotas"));
                for (i, branch) in remote_branches.into_iter().enumerate() {
                    let name = branch.name.clone();
                    let item = Item::new(format!("branch-remote-{i}"), name.clone())
                        .lead(icon(&icons::GITBRANCH, 14.).color(t.ink_3))
                        .meta(words::own("remote", "remota"))
                        .checked(branch.name == active_branch)
                        .on_pick(move |s: &mut State, tx| s.pick_branch(name.clone(), tx));
                    menu = menu.item(item);
                }
            }
        }
    }
    menu.build(theme)
}
