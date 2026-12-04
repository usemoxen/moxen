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
                let mut text_col = col().gap(2.).grow(1.).min_w(0.);
                text_col = text_col.child(
                    text(skill.folder.clone())
                        .font(type_::CODE_UI)
                        .color(t.ink_1),
                );
                text_col = text_col.child(
                    text(format!("{} · {}", skill.description, skill.source))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                );
                let mut row_el = row().w_full().items_center().gap(10.).px(16.).py(10.);
                row_el = row_el.child(text_col);
                if ui
                    .manager
                    .skill_edit
                    .as_ref()
                    .is_some_and(|(source, folder)| {
                        source == &skill.source && folder == &skill.folder
                    })
                {
                    let (_source, _folder) = (skill.source.clone(), skill.folder.clone());
                    row_el = row_el.child(
                        button(
                            row().h(24.).px(8.).items_center().radius(radius::SM),
                            &format!("skill-{}-close", skill.folder),
                            "Close",
                            t,
                        )
                        .on_press(move |s: &mut State| {
                            s.settings.manager.skill_edit = None;
                        })
                        .child(
                            text(language::desktop("Close", "Cerrar"))
                                .font(type_::SMALL)
                                .color(t.ink_2),
                        ),
                    );
                } else {
                    let (source, folder) = (skill.source.clone(), skill.folder.clone());
                    row_el = row_el.child(
                        button(
                            row().h(24.).px(8.).items_center().radius(radius::SM),
                            &format!("skill-{}-edit", skill.folder),
                            &format!("Edit {}", skill.folder),
                            t,
                        )
                        .disabled(!skill.editable)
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
                                .color(if skill.editable {
                                    t.accent_ink
                                } else {
                                    t.ink_disabled
                                }),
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

/// The Memory page: the memory settings the table carries, the embeddings
/// state, and the memory list with a filter.
pub fn memory(s: &State, theme: Theme, snapshot: &Snapshot, width: f32) -> Vec<El> {
    let ui = &s.settings;
    let t = theme.palette();
    let _ = snapshot;
    let mut out = Vec::new();
    // The embeddings engine, as the server sees it.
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
    // The memory list.
    let memories = s
        .source
        .server()
        .memories()
        .and_then(|arc| match arc.as_ref() {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let mut rows: Vec<El> = Vec::new();
    rows.push(row().px(16.).py(10.).child(field::search_field(
        "memory-filter",
        "Filter memories",
        &ui.manager.memory_query,
        language::desktop("Filter memories", "Filtrar recuerdos"),
        t,
        |s: &mut State| &mut s.settings.manager.memory_query,
    )));
    match memories {
        None => rows.push(
            text(message("mem.loading"))
                .font(type_::UI)
                .color(t.ink_3)
                .px(16.)
                .py(14.),
        ),
        Some(list) => {
            let filtered = filter_memories(&ui.manager.memory_query.text, &list);
            if filtered.is_empty() {
                rows.push(
                    text(message("mem.noMatch"))
                        .font(type_::UI)
                        .color(t.ink_3)
                        .px(16.)
                        .py(14.),
                );
            }
            for memory in filtered {
                rows.push(memory_row(s.source.server(), ui, theme, memory));
            }
        }
    }
    out.push(field::group(
        "memory-list",
        Some(language::desktop("Memories", "Memorias")),
        None,
        rows,
        theme,
    ));
    let _ = width;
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

fn memory_row(
    source: &dyn ThreadSource,
    ui: &super::Ui,
    theme: Theme,
    memory: &moxen_agent_data::settings::MemoryEntry,
) -> El {
    let t = theme.palette();
    let key = format!("memory-{}", memory.name.replace('/', "-"));
    let open = ui.manager.memory_open.as_deref() == Some(memory.name.as_str());
    let mut row_el = row().w_full().items_center().gap(8.).px(16.).py(8.);
    let _ = &mut row_el;
    let mut row_el = row().w_full().items_center().gap(8.).px(16.).py(8.);
    row_el = row_el.child(
        text(memory.name.clone())
            .font(type_::CODE_UI)
            .color(t.ink_1)
            .min_w(120.),
    );
    row_el = row_el.child(
        row()
            .px(6.)
            .py(1.)
            .radius(radius::FULL)
            .fill(if memory.scope == "global" {
                t.accent_soft
            } else {
                t.overlay_selected
            })
            .child(text(memory.scope.clone()).font(type_::MICRO).color(
                if memory.scope == "global" {
                    t.accent_ink
                } else {
                    t.ink_2
                },
            )),
    );
    row_el = row_el.child(
        text(memory.description.clone())
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.),
    );
    let name = memory.name.clone();
    row_el = row_el.child(
        button(
            row().h(24.).px(8.).items_center().radius(radius::SM),
            &format!("{key}-toggle"),
            &memory.name,
            t,
        )
        .on_press(move |s: &mut State| {
            let next = s.settings.manager.memory_open.as_deref() != Some(name.as_str());
            if next {
                let scope = memory_scope(s, &name);
                s.source.server_mut().read_memory(None, &name, &scope);
            }
            s.settings.manager.memory_open = next.then_some(name.clone());
        })
        .child(
            text(if open {
                language::desktop("Close", "Cerrar")
            } else {
                language::desktop("Open", "Abrir")
            })
            .font(type_::SMALL)
            .color(t.accent_ink),
        ),
    );
    let mut block = col().key(&key).w_full().child(row_el);
    if open {
        let body = source
            .memory_detail(&memory.name, &memory.scope)
            .and_then(|arc| match arc.as_ref() {
                Ok(entry) => entry.body.clone(),
                Err(_) => None,
            })
            .unwrap_or_default();
        block = block.child(
            row()
                .px(16.)
                .pb(10.)
                .child(text(body).font(type_::CODE_UI).color(t.ink_2).pr(16.)),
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
