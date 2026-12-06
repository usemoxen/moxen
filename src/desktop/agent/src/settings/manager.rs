//! The Skills manager and the Memory manager: what the server lists, with
//! enable toggles, provider scoping, the memory search and body view.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{Embeddings, MemoryList, Snapshot},
};
use moxen_ui::{
    Theme,
    controls::button,
    field,
    tokens::{radius, type_},
};
use rune::{El, TextEdit, col, row, text, text_input};

use crate::State;

/// The skills and memory pages' own state.
#[derive(Default)]
pub struct ManagerUi {
    /// The memory filter.
    pub memory_query: TextEdit,
    /// The memory whose body is open.
    pub memory_open: Option<String>,
    /// The MCP entry expanded on the MCP page.
    pub mcp_open: Option<String>,
    /// The model whose per-model editor page is open.
    pub editor_model: Option<String>,
    /// The skill being edited, as (source, folder).
    pub skill_edit: Option<(String, String)>,
    /// The skill text draft.
    pub skill_draft: TextEdit,
}

/// The Skills page: the manager's list, straight from the server.
pub fn skills(s: &State, theme: Theme, snapshot: &Snapshot, width: f32) -> Vec<El> {
    let _ = snapshot;
    let ui = &s.settings;
    let t = theme.palette();
    let list = s
        .source
        .server()
        .managed_skills()
        .and_then(|arc| match arc.as_ref() {
            Ok(list) => Some(list.clone()),
            Err(_) => None,
        });
    let mut rows: Vec<El> = Vec::new();
    match list {
        None => rows.push(
            text(message("skills.loading"))
                .font(type_::UI)
                .color(t.ink_3)
                .px(16.)
                .py(14.),
        ),
        Some(skills) if skills.is_empty() => rows.push(
            text(message("skills.empty"))
                .font(type_::UI)
                .color(t.ink_3)
                .px(16.)
                .py(14.),
        ),
        Some(skills) => {
            for skill in skills.iter() {
                // One line in the columns every skill shares: its folder,
                // where it comes from, and what it does, cut to the row.
                let mut row_el = row()
                    .w_full()
                    .h(44.)
                    .items_center()
                    .gap(12.)
                    .px(16.)
                    .child(
                        text(skill.folder.clone())
                            .font(type_::CODE_UI)
                            .color(t.ink_1)
                            .w(NAME_W - 40.)
                            .truncate(),
                    )
                    .child(
                        row().w(SCOPE_W + 24.).child(
                            row()
                                .h(18.)
                                .px(7.)
                                .items_center()
                                .radius(radius::FULL)
                                .border(1., t.line_2)
                                .child(
                                    text(skill.source.clone())
                                        .font(type_::MICRO)
                                        .color(t.ink_2)
                                        .truncate(),
                                ),
                        ),
                    )
                    .child(
                        text(skill.description.clone())
                            .font(type_::UI)
                            .color(if skill.enabled { t.ink_2 } else { t.ink_3 })
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    );
                if ui
                    .manager
                    .skill_edit
                    .as_ref()
                    .is_some_and(|(source, folder)| {
                        source == &skill.source && folder == &skill.folder
                    })
                {
                    row_el = row_el.child(
                        button(
                            row().h(26.).px(10.).items_center().radius(radius::SM),
                            &format!("skill-{}-close", skill.folder),
                            "Close",
                            t,
                        )
                        .fill(rune::Color::TRANSPARENT)
                        .on_press(move |s: &mut State| {
                            s.settings.manager.skill_edit = None;
                        })
                        .child(
                            text(language::desktop("Close", "Cerrar"))
                                .font(type_::SMALL)
                                .color(t.ink_2),
                        ),
                    );
                } else if skill.editable {
                    let (source, folder) = (skill.source.clone(), skill.folder.clone());
                    row_el = row_el.child(
                        button(
                            row().h(26.).px(10.).items_center().radius(radius::SM),
                            &format!("skill-{}-edit", skill.folder),
                            &format!("Edit {}", skill.folder),
                            t,
                        )
                        .fill(rune::Color::TRANSPARENT)
                        .on_press(move |s: &mut State| {
                            s.source
                                .server_mut()
                                .read_skill_text(None, &source, &folder);
                            let text = s
                                .source
                                .server()
                                .skill_text(&source, &folder)
                                .and_then(|arc| match arc.as_ref() {
                                    Ok(text) => Some(text.clone()),
                                    Err(_) => None,
                                })
                                .unwrap_or_default();
                            s.settings.manager.skill_draft = TextEdit::new(text);
                            s.settings.manager.skill_edit = Some((source.clone(), folder.clone()));
                        })
                        .child(
                            text(language::desktop("Edit", "Editar"))
                                .font(type_::SMALL)
                                .color(t.ink_2),
                        ),
                    );
                }
                let enabled = skill.enabled;
                let mut switch = rune_kit::Switch::new(enabled)
                    .hide_label()
                    .label(format!("Enable {}", skill.folder));
                {
                    let (source, folder) = (skill.source.clone(), skill.folder.clone());
                    switch = switch.on_toggle(move |s: &mut State| {
                        s.source
                            .server_mut()
                            .set_skill_enabled(None, &source, &folder, !enabled);
                    });
                }
                row_el = row_el.child(switch.build(&moxen_ui::kit::kit(theme)));
                rows.push(row_el);
            }
        }
    }
    let mut out = vec![field::group(
        "skills-installed",
        Some(language::desktop("Installed", "Instaladas")),
        Some(message("skills.description")),
        rows,
        theme,
    )];
    // The skill text editor, under the list.
    if let Some((source, folder)) = ui.manager.skill_edit.clone() {
        let save_source = source.clone();
        let save_folder = folder.clone();
        let previous = s
            .source
            .server()
            .skill_text(&source, &folder)
            .and_then(|arc| match arc.as_ref() {
                Ok(text) => Some(text.clone()),
                Err(_) => None,
            })
            .unwrap_or_default();
        let mut editor = col().gap(8.);
        editor = editor.child(
            text(format!("{source}/{folder}"))
                .font(type_::CODE_UI)
                .color(t.ink_2),
        );
        editor = editor.child(
            text_input(&ui.manager.skill_draft, type_::CODE)
                .key("skill-text")
                .w_full()
                .min_h(120.)
                .label(&folder)
                .caret(t.ink_1, t.accent_soft)
                .fill(t.surface_sunk)
                .radius(radius::SM)
                .border_sides([1., 1., 1., 1.], t.line_2)
                .on_edit(|s: &mut State| &mut s.settings.manager.skill_draft),
        );
        editor = editor.child(
            row()
                .gap(8.)
                .child(
                    field::primary_button("skill-save", language::desktop("Save", "Guardar"), t)
                        .on_press(move |s: &mut State| {
                            let draft = s.settings.manager.skill_draft.text.clone();
                            s.source.server_mut().save_skill(
                                None,
                                &save_source,
                                &save_folder,
                                &draft,
                                &previous,
                            );
                            s.settings.manager.skill_edit = None;
                            s.settings.collect(s.source.server_mut());
                        }),
                )
                .child(
                    field::secondary_button(
                        "skill-cancel",
                        language::desktop("Close", "Cerrar"),
                        theme,
                    )
                    .on_press(|s: &mut State| s.settings.manager.skill_edit = None),
                ),
        );
        out.push(field::group(
            "skill-editing",
            None,
            None,
            vec![editor],
            theme,
        ));
    }
    let _ = width;
    out
}

/// The Memory page's own cards, under the memory settings the table
/// carries: semantic search, as the server's embeddings engine stands, and
/// every memory, filtered as the reader types, each opening to its text in
/// place. It used to be a page of its own beside Memory, "Memory manager".
pub fn memory(s: &State, theme: Theme, snapshot: &Snapshot, width: f32) -> Vec<El> {
    let ui = &s.settings;
    let t = theme.palette();
    let _ = (snapshot, width);
    let mut out = Vec::new();
    let embeddings = s
        .source
        .server()
        .embeddings()
        .and_then(|arc| match arc.as_ref() {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    if let Some(embeddings) = embeddings {
        out.push(embeddings_group(s, theme, &embeddings));
    }
    let memories = s
        .source
        .server()
        .memories()
        .and_then(|arc| match arc.as_ref() {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let mut rows: Vec<El> = Vec::new();
    rows.push(
        row().w_full().px(16.).pt(14.).pb(10.).child(
            field::search_field(
                "memory-filter",
                language::desktop("Filter memories", "Filtrar recuerdos"),
                &ui.manager.memory_query,
                language::desktop("Filter memories", "Filtrar recuerdos"),
                t,
                |s: &mut State| &mut s.settings.manager.memory_query,
            )
            .w_full(),
        ),
    );
    let quiet = |line: &str| {
        text(line.to_string())
            .font(type_::UI)
            .color(t.ink_3)
            .px(16.)
            .py(14.)
    };
    let mut count = None;
    match memories {
        None => rows.push(quiet(message("mem.loading"))),
        Some(list) => {
            count = Some(list.memories.len());
            let filtered = filter_memories(&ui.manager.memory_query.text, &list);
            if filtered.is_empty() {
                rows.push(quiet(message("mem.noMatch")));
            }
            let mut list_el = col().w_full().px(8.).pb(8.).gap(1.);
            for memory in filtered {
                list_el = list_el.child(memory_row(s.source.server(), ui, theme, memory));
            }
            rows.push(list_el);
        }
    }
    // One card: the filter and the list read as one piece, without a
    // hairline between the field and its results.
    let title = match count {
        Some(count) => format!("{} {count}", language::desktop("Memories", "Recuerdos")),
        None => language::desktop("Memories", "Recuerdos").to_string(),
    };
    out.push(
        col()
            .w_full()
            .gap(8.)
            .child(
                text(title)
                    .key("memory-list-title")
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .px(4.),
            )
            .child(field::group(
                "memory-list",
                None,
                None,
                vec![col().w_full().children(rows)],
                theme,
            )),
    );
    out
}

fn filter_memories<'a>(
    query: &str,
    list: &'a MemoryList,
) -> Vec<&'a moxen_agent_data::settings::MemoryEntry> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    list.memories
        .iter()
        .filter(|memory| {
            words.iter().all(|word| {
                memory.name.to_lowercase().contains(word)
                    || memory.description.to_lowercase().contains(word)
            })
        })
        .collect()
}

/// The width of the name column, so every memory's scope and description
/// start on the same edge.
const NAME_W: f32 = 230.;
/// The width of the scope column.
const SCOPE_W: f32 = 64.;

/// One memory: its name, its scope and its description on one line, in
/// columns every row shares; the whole row opens the memory's text under it.
fn memory_row(
    source: &dyn ThreadSource,
    ui: &super::Ui,
    theme: Theme,
    memory: &moxen_agent_data::settings::MemoryEntry,
) -> El {
    let t = theme.palette();
    let key = format!("memory-{}", memory.name.replace('/', "-"));
    let open = ui.manager.memory_open.as_deref() == Some(memory.name.as_str());
    let project = memory.scope != "global";
    let chip = row()
        .h(18.)
        .px(7.)
        .items_center()
        .radius(radius::FULL)
        .fill(if project {
            t.accent_soft
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            1.,
            if project {
                rune::Color::TRANSPARENT
            } else {
                t.line_2
            },
        )
        .child(
            text(memory.scope.clone())
                .font(type_::MICRO)
                .color(if project { t.accent_ink } else { t.ink_2 }),
        );
    let line = row()
        .w_full()
        .h(34.)
        .px(8.)
        .gap(12.)
        .items_center()
        .child(
            text(memory.name.clone())
                .font(type_::CODE_UI)
                .color(t.ink_1)
                .w(NAME_W)
                .truncate(),
        )
        .child(row().w(SCOPE_W).child(chip))
        .child(
            text(memory.description.clone())
                .font(type_::UI)
                .color(t.ink_2)
                .grow(1.)
                .min_w(0.)
                .truncate(),
        )
        .child(
            rune::icon(
                if open {
                    &moxen_ui::icons::DOWN
                } else {
                    &moxen_ui::icons::RIGHT
                },
                13.,
            )
            .color(t.ink_3),
        );
    let name = memory.name.clone();
    let head = button(line, &format!("{key}-toggle"), &memory.name, t)
        .radius(radius::SM)
        .expanded(open)
        .on_press(move |s: &mut State| {
            let next = s.settings.manager.memory_open.as_deref() != Some(name.as_str());
            if next {
                let scope = memory_scope(s, &name);
                s.source.server_mut().read_memory(None, &name, &scope);
            }
            s.settings.manager.memory_open = next.then_some(name.clone());
        });
    let mut block = col().key(&key).w_full().child(head);
    if open {
        let body = source
            .memory_detail(&memory.name, &memory.scope)
            .and_then(|arc| match arc.as_ref() {
                Ok(entry) => entry.body.clone(),
                Err(_) => None,
            });
        // The memory's text, wrapped and selectable, in a sunk box under
        // its row; a long one scrolls in place.
        let inner = match body {
            Some(body) => text(body)
                .font(type_::UI)
                .color(t.ink_1)
                .w_full()
                .wrap()
                .selectable(true),
            None => text(message("mem.loading")).font(type_::UI).color(t.ink_3),
        };
        block = block.child(
            col().w_full().px(8.).pb(8.).child(
                col()
                    .key(format!("{key}-body"))
                    .w_full()
                    .max_h(320.)
                    .padding(12.)
                    .radius(radius::MD)
                    .fill(t.surface_sunk)
                    .border(1., t.line_1)
                    .scroll(rune::ScrollSpec::default())
                    .child(inner),
            ),
        );
    }
    block
}

fn memory_scope(s: &State, name: &str) -> String {
    s.source
        .server()
        .memories()
        .and_then(|arc| match arc.as_ref() {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        })
        .and_then(|list| {
            list.memories
                .iter()
                .find(|memory| memory.name == name)
                .map(|memory| memory.scope.clone())
        })
        .unwrap_or_else(|| "global".into())
}

/// The embeddings engine card: its state, and the actions it offers.
fn embeddings_group(s: &State, theme: Theme, embeddings: &Embeddings) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let busy = embeddings.busy;
    let state = embeddings.state.clone();
    let mut row_el = row().w_full().items_center().gap(10.).px(16.).py(12.);
    row_el = row_el.child(
        col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(
                text(language::desktop("Semantic search", "Búsqueda semántica"))
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
            )
            .child(text(embeddings.line()).font(type_::SMALL).color(t.ink_3)),
    );
    let on = embeddings.state == "ready" || embeddings.state == "loading";
    let mut switch = rune_kit::Switch::new(on)
        .hide_label()
        .label(language::desktop(
            "Memory embeddings",
            "Incrustaciones de memoria",
        ));
    if on {
        switch = switch.on_toggle(|s: &mut State| {
            s.source.server_mut().unload_embeddings();
        });
    } else {
        switch = switch.on_toggle(|s: &mut State| {
            s.source.server_mut().setup_embeddings(false);
        });
    }
    row_el = row_el.child(switch.build(&moxen_ui::kit::kit(theme)));
    let mut rows = vec![row_el];
    if busy {
        rows.push(
            row().px(16.).pb(10.).child(
                text(language::desktop("Working…", "Trabajando…"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            ),
        );
    }
    let _ = (s, ui, state);
    field::group(
        "memory-embeddings",
        Some(language::desktop("Search", "Búsqueda")),
        None,
        rows,
        theme,
    )
}
