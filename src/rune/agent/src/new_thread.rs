use moxen_ui::{
    Palette, Theme, controls, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{
    Align, El, FileDialogOptions, InlineAlign, InlineBox, ScrollSpec, col, el, icon, row, text,
    text_input,
};

use crate::{
    MOD, TITLEBAR,
    sidebar::project_color,
    state::{EFFORTS, ENVIRONMENTS, MODELS, MODES, PERMISSIONS, Picker, State},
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
    let project = &snap.projects[s.project].name;
    let machine = &snap.machines[s.machine];
    let clauses = [
        sentence_chip(
            s,
            theme,
            Picker::Project,
            project,
            "in",
            "",
            controls::project_badge(project, 28., project_color(s.project, t)),
        ),
        sentence_chip(
            s,
            theme,
            Picker::Machine,
            machine,
            "on",
            ",",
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
        sentence_chip(
            s,
            theme,
            Picker::Environment,
            ENVIRONMENTS[s.environment],
            "in",
            ".",
            icon(&icons::WORKTREE, 22.).color(t.ink_2),
        ),
    ];
    let mut wording = format!("{}. Let's start a thread\n", s.greeting);
    let mut used = 0.;
    let mut offsets = [0; 3];
    // Rune's inline boxes do not form break opportunities on a whitespace-only line.
    for (i, (slot, _)) in clauses.iter().enumerate() {
        if used > 0. && used + slot.width() > width {
            wording.push('\n');
            used = 0.;
        }
        offsets[i] = wording.len();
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
    let model_ink = if s.model == 2 {
        t.provider_codex
    } else {
        t.provider_claude
    };
    let mode_ink = [t.ink_2, t.mode_research, t.mode_orchestrate, t.mode_review][s.mode];
    let mode = controls::picker_chip(
        "mode",
        "Mode",
        text(MODES[s.mode]).font(type_::UI_MEDIUM).color(mode_ink),
        t,
        s.picker == Some(Picker::Mode),
    )
    .on_press(|s: &mut State| s.toggle_picker(Picker::Mode));
    let model = controls::button(
        row().h(26.).items_center().gap(6.).pl(6.),
        "model",
        "Model",
        t,
    )
    .expanded(s.picker == Some(Picker::Model))
    .child(icon(&icons::PROVIDER, 14.).color(model_ink))
    .child(
        text(MODELS[s.model])
            .font(type_::UI_MEDIUM)
            .color(model_ink),
    )
    .on_press(|s: &mut State| s.toggle_picker(Picker::Model));
    let effort = controls::picker_chip(
        "effort",
        "Effort",
        text(EFFORTS[s.effort])
            .font(type_::UI_MEDIUM)
            .color(t.effort),
        t,
        s.picker == Some(Picker::Effort),
    )
    .on_press(|s: &mut State| s.toggle_picker(Picker::Effort));
    let access = controls::picker_chip(
        "permission",
        "Permissions",
        row()
            .items_center()
            .gap(6.)
            .child(icon(&icons::LOCK, 12.).color(t.ink_2))
            .child(
                text(PERMISSIONS[s.permission])
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_2),
            ),
        t,
        s.picker == Some(Picker::Permission),
    )
    .on_press(|s: &mut State| s.toggle_picker(Picker::Permission));
    let sep = || text("·").font(type_::UI).color(t.ink_3);
    let header = row()
        .w_full()
        .items_center()
        .gap(2.)
        .child(mode)
        .child(sep())
        .child(model)
        .child(sep())
        .child(effort)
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
    let attach = controls::icon_button("attach", "Attach files", &icons::ATTACH, t, true)
        .on_press_tx(|_: &mut State, tx| {
            tx.open_files(
                FileDialogOptions {
                    title: "Attach files".into(),
                    ..Default::default()
                },
                |s: &mut State, result, _| match result {
                    Ok(Some(files)) => s.attachments.extend(files),
                    Ok(None) => (),
                    Err(error) => s.message = Some(format!("Couldn't attach files: {error}")),
                },
            )
        });
    let mut footer = row().w_full().h(30.).items_center().gap(4.).child(attach);
    if !s.attachments.is_empty() {
        let count = format!("{} attached · Clear", s.attachments.len());
        footer = footer.child(
            controls::button(row().center().px(5.).h(26.), "clear-files", &count, t)
                .child(text(&count).font(type_::SMALL).color(t.ink_2))
                .on_press(|s: &mut State| s.attachments.clear()),
        );
    }
    footer = footer
        .child(el().grow(1.))
        .child(controls::icon_button(
            "improve",
            "Improve draft is not connected in this preview",
            &icons::SPARK,
            t,
            false,
        ))
        .child(
            controls::icon_button(
                "copy",
                "Copy draft",
                &icons::COPY,
                t,
                !s.edit.text.is_empty(),
            )
            .on_press_tx(|s: &mut State, tx| tx.copy(s.edit.text.clone())),
        )
        .child(controls::icon_button(
            "external",
            "External editor is not connected in this preview",
            &icons::EXTERNAL,
            t,
            false,
        ))
        .child(el().size(1., 14.).fill(t.line_2))
        .child(send);
    let card = controls::composer(
        &s.edit,
        theme,
        header,
        footer,
        |s: &mut State| &mut s.edit,
        State::send,
    )
    .on_drop_files(|s: &mut State, paths, _| s.attachments.extend_from_slice(paths));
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
    let mut wrap = col().w_full().gap(7.).child(card).child(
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
    let head = format!("Recent in {}", snap.projects[s.project].name);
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
        .filter(|th| th.project == s.project && th.parent.is_none() && !th.settled)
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
                    moxen_backdrops::scene_for_model(MODELS[s.model]),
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

fn search(s: &State, theme: Theme, sidebar_open: bool) -> El {
    let t = theme.palette();
    let query = s.query.text.trim().to_lowercase();
    let mut results = s
        .source
        .snapshot()
        .threads
        .iter()
        .filter(|thread| thread.title.to_lowercase().contains(&query))
        .take(8)
        .peekable();
    let mut panel = col()
        .key("search-popup")
        .w(360.)
        .padding(8.)
        .gap(3.)
        .role("dialog")
        .label("Search threads")
        .radius(radius::LG)
        .fill(t.surface_float)
        .modal(true, |s: &mut State| s.picker = None);
    panel = if sidebar_open {
        panel
            .anchored_fit("search", rune::Side::Bottom, Align::Start, 8.)
            .focus_return("search")
    } else {
        panel.anchored_fit("titlebar", rune::Side::Bottom, Align::Center, 8.)
    };
    let first = results.peek().map(|t| t.id.clone());
    panel = panel.child(
        col()
            .w_full()
            .padding(8.)
            .radius(radius::SM)
            .fill(t.surface_sunk)
            .child(
                text_input(&s.query, type_::BODY)
                    .key("search-query")
                    .single_line()
                    .w_full()
                    .label("Search threads")
                    .placeholder("Search mock threads…", t.ink_3)
                    .caret(t.ink_1, t.accent_soft)
                    .autofocus()
                    .on_edit(|s: &mut State| &mut s.query)
                    .on_submit(move |s: &mut State, _| {
                        if let Some(id) = &first {
                            s.open_thread(id);
                        }
                    }),
            ),
    );
    if results.peek().is_none() {
        panel = panel.child(text("No matches").font(type_::SMALL).color(t.ink_3));
    }
    for thread in results {
        let id = thread.id.clone();
        panel = panel.child(
            controls::modal_item(&format!("result-{id}"), &thread.title, false, t)
                .on_press(move |s: &mut State| s.open_thread(&id)),
        );
    }
    Elevation::Float.apply(
        panel.child(
            row()
                .justify_end()
                .child(controls::keycap(&format!("{MOD}K"), t)),
        ),
        theme,
    )
}

pub fn popup(s: &State, theme: Theme, picker: Picker, sidebar_open: bool) -> El {
    let t = theme.palette();
    let snap = s.source.snapshot();
    let checkout = format!("the checkout on {}", snap.projects[s.project].branch);
    let (label, items, selected, width): (&str, Vec<&str>, usize, f32) = match picker {
        Picker::Project => (
            "Project",
            snap.projects
                .iter()
                .map(|project| project.name.as_str())
                .collect(),
            s.project,
            222.,
        ),
        Picker::Machine => (
            "Machine",
            snap.machines.iter().map(String::as_str).collect(),
            s.machine,
            235.,
        ),
        Picker::Environment => (
            "Environment",
            vec![ENVIRONMENTS[0], &checkout],
            s.environment,
            270.,
        ),
        Picker::Mode => ("Mode", MODES.to_vec(), s.mode, 240.),
        Picker::Model => ("Model", MODELS.to_vec(), s.model, 260.),
        Picker::Effort => ("Effort", EFFORTS.to_vec(), s.effort, 160.),
        Picker::Permission => ("Permissions", PERMISSIONS.to_vec(), s.permission, 250.),
        Picker::Search => return search(s, theme, sidebar_open),
    };
    let align = if picker == Picker::Permission {
        Align::End
    } else {
        Align::Start
    };
    controls::menu(picker.key(), label, width, align, theme, |s: &mut State| {
        s.picker = None
    })
    .child(
        col()
            .w_full()
            .gap(2.)
            .focus_group()
            .children(items.into_iter().enumerate().map(|(i, label)| {
                let item = controls::modal_item(&format!("choice-{i}"), label, i == selected, t)
                    .focusable(true)
                    .focus_selected(i == selected)
                    .on_press_tx(move |s: &mut State, tx| s.pick(picker, i, tx));
                if i == selected {
                    item.autofocus()
                } else {
                    item
                }
            })),
    )
}
