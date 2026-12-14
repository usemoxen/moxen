use moxen_ui::{
    Palette, Theme, controls, icons,
    popover::{Item, Menu, Nav},
    tokens::{radius, type_},
};
use rune::{El, InlineAlign, InlineBox, ScrollSpec, col, el, icon, row, text};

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
    let drawing_width = if picker == Picker::Project { 28. } else { 22. };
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
    let project = project_idx
        .and_then(|i| snap.projects.get(i))
        .map(|p| p.name.as_str())
        .unwrap_or("no project");
    let is_git_repo = project_idx
        .and_then(|i| snap.projects.get(i))
        .is_some_and(|p| p.is_git_repo == Some(true));
    let machine = snap
        .machines
        .get(s.machine)
        .map(String::as_str)
        .unwrap_or("");
    let project_badge_el = if let Some(idx) = project_idx {
        controls::project_badge(project, 28., project_color(idx, t))
    } else {
        icon(&icons::FOLDER, 22.).color(t.ink_3)
    };
    let mut clauses = vec![
        sentence_chip(
            s,
            theme,
            Picker::Project,
            project,
            "in",
            "",
            project_badge_el,
        ),
        sentence_chip(
            s,
            theme,
            Picker::Machine,
            machine,
            "on",
            if is_git_repo { "," } else { "." },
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
    if is_git_repo {
        clauses.push(sentence_chip(
            s,
            theme,
            Picker::Environment,
            &crate::state::environments()[s.environment],
            "in",
            ".",
            icon(&icons::WORKTREE, 22.).color(t.ink_2),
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
        model = model.child(text(effort_label).font(type_::SMALL).color(t.effort));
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
    let sep = || text("·").font(type_::UI).color(t.ink_3);
    let header = row()
        .w_full()
        .items_center()
        .gap(2.)
        .child(mode)
        .child(sep())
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
    let files = (!s.attachments.is_empty())
        .then(|| crate::attachments_ui::strip(&s.attachments, &s.image_pills, theme));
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
    let Some(project_idx) = s.project.filter(|&i| i < snap.projects.len()) else {
        return col().key("recent").w_full();
    };
    let head = words::recent_in(&snap.projects[project_idx].name);
    let mut list = col().key("recent").w_full().child(
        row()
            .h(32.)
            .items_start()
            .px(8.)
            .child(text(head).font(type_::SMALL).color(t.ink_3)),
    );
    for thread in snap
        .threads
        .iter()
        .filter(|th| th.project == project_idx && th.parent.is_none() && !th.settled)
        .take(3)
    {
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
        .w(content_width)
        .pt(top)
        .pb(32.)
        .child(icon(&icons::MARK, 42.).color(t.ink_1))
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
                .absolute(0., 0.)
                .size(width, height - TITLEBAR)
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
                .items_center()
                .scroll(ScrollSpec::default())
                .child(content),
        )
}

pub fn popup(s: &State, theme: Theme, picker: Picker) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let branch = s
        .branch
        .as_deref()
        .or_else(|| {
            s.project
                .and_then(|i| snap.projects.get(i))
                .map(|p| p.branch.as_str())
                .filter(|b| !b.is_empty())
        })
        .unwrap_or("main");
    let checkout = format!("the checkout on {branch}");
    // The sentence chips' own choices: the projects and machines the server
    // lists, and where the thread starts. Everything else on the composer
    // opens one of the pickers' menus.
    let (label, items, selected, width): (&str, Vec<String>, usize, f32) = match picker {
        Picker::Project => (
            words::own("Project", "Proyecto"),
            snap.projects
                .iter()
                .map(|project| project.name.clone())
                .collect(),
            s.project.unwrap_or(0),
            232.,
        ),
        Picker::Machine => (
            words::own("Machine", "Máquina"),
            snap.machines.clone(),
            s.machine,
            235.,
        ),
        Picker::Environment => (
            words::own("Environment", "Entorno"),
            vec![crate::state::environments()[0].clone(), checkout],
            s.environment,
            292.,
        ),
    };
    let lead = |i: usize| match picker {
        Picker::Project => {
            controls::project_badge(&snap.projects[i].name, 16., project_color(i, t))
        }
        Picker::Machine => icon(
            if i == 0 {
                &icons::LAPTOP
            } else {
                &icons::SERVER
            },
            15.,
        )
        .color(t.ink_2),
        _ => icon(&icons::WORKTREE, 15.).color(t.ink_2),
    };
    // The popup carries its own key beside the chip's, so a test (and the
    // focus code) can tell the open menu from the chip it anchored to.
    let mut menu = Menu::new(format!("{}-popup", picker.key()), label)
        .width(width)
        .max_height(320.)
        .anchor(picker.key(), rune::Side::Bottom, rune::Align::Start, 8.)
        .cursor(
            s.menu_cursor,
            Nav::new(State::menu_cursor_of, State::set_menu_cursor),
        )
        .dismiss(|s: &mut State, _| s.picker = None);
    let q = s.picker_query.text.trim().to_ascii_lowercase();
    match picker {
        Picker::Project => {
            menu = menu.search(
                &s.picker_query,
                |s: &mut State| &mut s.picker_query,
                words::own("Search projects", "Buscar proyectos"),
                |s: &mut State, _| s.menu_cursor = 0,
            );
            for (i, label) in items.into_iter().enumerate() {
                if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) {
                    continue;
                }
                menu = menu.item(
                    Item::new(format!("choice-{i}"), label.clone())
                        .lead(lead(i))
                        .checked(i == selected)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, i, tx)),
                );
            }
        }
        Picker::Environment => {
            let project_id = s
                .project
                .and_then(|i| snap.projects.get(i))
                .map(|p| p.id.clone())
                .unwrap_or_default();
            let git = (!project_id.is_empty())
                .then(|| s.source.server().project_git(&project_id))
                .flatten();
            let branches = git.map(|g| g.branches).unwrap_or_default();
            if !branches.is_empty() {
                menu = menu.search(
                    &s.picker_query,
                    |s: &mut State| &mut s.picker_query,
                    words::own("Search branches", "Buscar ramas"),
                    |s: &mut State, _| s.menu_cursor = 0,
                );
            }
            for (i, label) in items.into_iter().enumerate() {
                if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) {
                    continue;
                }
                menu = menu.item(
                    Item::new(format!("choice-{i}"), label.clone())
                        .lead(lead(i))
                        .checked(i == selected)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, i, tx)),
                );
            }
            let local_names: std::collections::HashSet<&str> = branches
                .iter()
                .filter(|b| !b.remote)
                .map(|b| b.name.as_str())
                .collect();
            let mut local_idx = 0usize;
            let mut remote_idx = 0usize;
            for b in &branches {
                if !q.is_empty() && !b.name.to_ascii_lowercase().contains(&q) {
                    continue;
                }
                if b.remote {
                    let short = b
                        .name
                        .split_once('/')
                        .map(|(_, rest)| rest)
                        .unwrap_or(&b.name);
                    if local_names.contains(short) {
                        continue;
                    }
                    let key = format!("branch-remote-{remote_idx}");
                    remote_idx += 1;
                    let name = b.name.clone();
                    menu = menu.item(
                        Item::new(key, name.clone())
                            .lead(icon(&crate::glyphs::BRANCH, 14.).color(t.ink_3))
                            .checked(branch == name)
                            .on_pick(move |s: &mut State, tx| s.pick_branch(name.clone(), tx)),
                    );
                } else {
                    let key = format!("branch-local-{local_idx}");
                    local_idx += 1;
                    let name = b.name.clone();
                    menu = menu.item(
                        Item::new(key, name.clone())
                            .lead(icon(&crate::glyphs::BRANCH, 14.).color(t.ink_2))
                            .checked(branch == name)
                            .on_pick(move |s: &mut State, tx| s.pick_branch(name.clone(), tx)),
                    );
                }
            }
        }
        Picker::Machine => {
            for (i, label) in items.into_iter().enumerate() {
                menu = menu.item(
                    Item::new(format!("choice-{i}"), label.clone())
                        .lead(lead(i))
                        .checked(i == selected)
                        .on_pick(move |s: &mut State, tx| s.pick(picker, i, tx)),
                );
            }
        }
    }
    menu.build(theme)
}
