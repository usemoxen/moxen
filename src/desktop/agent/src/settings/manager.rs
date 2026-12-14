//! The Skills manager and the Memory manager: what the server lists, with
//! enable toggles, provider scoping, the memory search and body view.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{MemoryList, Snapshot},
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
    /// The memory list's scope filter: empty for all, else `global` or
    /// `project`.
    pub memory_scope: String,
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
    let quiet = |line: &str| {
        text(line.to_string())
            .font(type_::UI)
            .color(t.ink_3)
            .px(16.)
            .py(14.)
    };
    let mut out: Vec<El> = Vec::new();
    match list {
        None => out.push(field::group(
            "skills-loading",
            None,
            None,
            vec![quiet(message("skills.loading"))],
            theme,
        )),
        Some(skills) => {
            // Where a skill lives decides who sees it: the shared folder
            // serves every provider, Claude Code's its own.
            let sources: [(&str, &str, &str); 2] = [
                (
                    "agents",
                    language::desktop("Every provider", "Todos los proveedores"),
                    "~/.agents/skills",
                ),
                ("claude", "Claude Code", "~/.claude/skills"),
            ];
            let mut seen: Vec<&str> = sources.iter().map(|(id, _, _)| *id).collect();
            let mut groups: Vec<(String, String, String)> = sources
                .iter()
                .map(|(id, title, dir)| (id.to_string(), title.to_string(), dir.to_string()))
                .collect();
            for skill in skills.iter() {
                if !seen.contains(&skill.source.as_str()) {
                    seen.push(skill.source.as_str());
                    groups.push((skill.source.clone(), skill.source.clone(), String::new()));
                }
            }
            for (source, title, dir) in groups {
                let mine: Vec<_> = skills
                    .iter()
                    .filter(|skill| skill.source == source)
                    .collect();
                let mut rows: Vec<El> = Vec::new();
                if mine.is_empty() {
                    rows.push(quiet(&format!(
                        "{} {dir}",
                        language::desktop("No skills in", "No hay habilidades en")
                    )));
                }
                for skill in mine {
                    rows.push(skill_row(ui, theme, skill));
                }
                let head = row()
                    .w_full()
                    .h(28.)
                    .items_center()
                    .gap(8.)
                    .px(2.)
                    .child(text(title).font(type_::SECTION).color(t.ink_1))
                    .child(text(dir).font(type_::CODE_UI).color(t.ink_3));
                out.push(col().w_full().gap(8.).child(head).child(field::group(
                    &format!("skills-{source}"),
                    None,
                    None,
                    rows,
                    theme,
                )));
            }
            if skills.is_empty() {
                out.push(
                    text(message("skills.empty"))
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .px(4.),
                );
            }
        }
    }
    out.push(
        text(message("skills.description"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .px(4.)
            .w_full()
            .wrap(),
    );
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

/// The Memory page: its settings in one card — the engine's state read
/// into the embeddings row rather than a second switch for the same thing —
/// then every memory, filtered by scope and by what the reader types, each
/// opening to its text in place.
#[allow(clippy::too_many_arguments)]
pub fn memory(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let ui = &s.settings;
    let t = theme.palette();
    let data = s.source.server();
    let embeddings = data.embeddings().and_then(|arc| match arc.as_ref() {
        Ok(value) => Some(value.clone()),
        Err(_) => None,
    });
    let mut settings: Vec<El> = Vec::new();
    let embeddings_on = snapshot
        .find("memoryEmbeddings")
        .is_some_and(super::render::switch_checked);
    for view in super::pages::page_rows(snapshot, "memory") {
        match view.key.as_str() {
            "memoryEmbeddings" => {
                let status = embeddings.as_ref().filter(|_| embeddings_on).map(|engine| {
                    if engine.busy && engine.state != "loading" {
                        language::desktop("Setting up…", "Preparando…").to_string()
                    } else {
                        engine.line()
                    }
                });
                settings.extend(super::render::setting_row_described(
                    data,
                    ui,
                    snapshot,
                    view,
                    status.as_deref(),
                    theme,
                    width,
                    popups,
                ));
                // On, but the engine is not running and not on its way: the
                // one way back is to set it up again.
                if let Some(engine) = embeddings.as_ref().filter(|engine| {
                    embeddings_on
                        && !engine.busy
                        && !matches!(engine.state.as_str(), "ready" | "loading")
                }) {
                    let _ = engine;
                    settings.push(
                        row().w_full().px(16.).pb(12.).justify_end().child(
                            field::secondary_button(
                                "memory-embeddings-setup",
                                language::desktop("Set up again", "Volver a preparar"),
                                theme,
                            )
                            .on_press(|s: &mut State| {
                                s.source.server_mut().setup_embeddings(false);
                            }),
                        ),
                    );
                }
            }
            "memoryEmbeddingLoading" if !embeddings_on => {}
            _ => settings.extend(super::render::setting_row(
                data, ui, snapshot, view, theme, width, popups,
            )),
        }
    }
    let mut out = Vec::new();
    if !settings.is_empty() {
        out.push(field::group("memory-settings", None, None, settings, theme));
    }
    let memories = data.memories().and_then(|arc| match arc.as_ref() {
        Ok(value) => Some(value.clone()),
        Err(_) => None,
    });
    let quiet = |line: &str| {
        text(line.to_string())
            .font(type_::UI)
            .color(t.ink_3)
            .px(16.)
            .py(14.)
    };
    let mut rows: Vec<El> = Vec::new();
    let (mut global, mut project, mut count) = (0, 0, None);
    match &memories {
        None => rows.push(quiet(message("mem.loading"))),
        Some(list) => {
            count = Some(list.memories.len());
            global = list.memories.iter().filter(|m| m.scope == "global").count();
            project = list.memories.len() - global;
            // With one scope only there is no filter to apply.
            let scope = if global > 0 && project > 0 {
                ui.manager.memory_scope.as_str()
            } else {
                ""
            };
            let filtered: Vec<_> = filter_memories(&ui.manager.memory_query.text, list)
                .into_iter()
                .filter(|m| match scope {
                    "global" => m.scope == "global",
                    "project" => m.scope != "global",
                    _ => true,
                })
                .collect();
            if list.memories.is_empty() {
                rows.push(quiet(language::desktop(
                    "No memories yet. Agents save what they learn here as they work.",
                    "Aún no hay memorias. Los agentes guardan aquí lo que aprenden.",
                )));
            } else if filtered.is_empty() {
                rows.push(quiet(message("mem.noMatch")));
            }
            for memory in filtered {
                rows.push(memory_row(data, ui, theme, memory));
            }
        }
    }
    let scopes = vec![
        (String::new(), language::desktop("All", "Todas").to_string()),
        (
            "global".to_string(),
            format!("{} {global}", language::desktop("Global", "Globales")),
        ),
        (
            "project".to_string(),
            format!("{} {project}", language::desktop("Project", "Proyecto")),
        ),
    ];
    let mut head = row()
        .w_full()
        .h(28.)
        .items_center()
        .gap(10.)
        .px(2.)
        .child(
            text(language::desktop("Memories", "Recuerdos"))
                .key("memory-list-title")
                .font(type_::SECTION)
                .color(t.ink_1),
        )
        .children(count.map(|count| text(count.to_string()).font(type_::UI).color(t.ink_3)))
        .child(rune::el().grow(1.));
    // The scope filter only earns its place when both scopes hold memories.
    if global > 0 && project > 0 {
        head = head.child(field::segmented(
            "memory-scope",
            language::desktop("Scope", "Ámbito"),
            &scopes,
            &ui.manager.memory_scope,
            t,
            |s: &mut State, value: &str| {
                s.settings.manager.memory_scope = value.to_string();
            },
        ));
    }
    if count.is_some_and(|count| count > 0) {
        head = head.child(
            field::search_field(
                "memory-filter",
                language::desktop("Filter memories", "Filtrar recuerdos"),
                &ui.manager.memory_query,
                language::desktop("Filter", "Filtrar"),
                t,
                |s: &mut State| &mut s.settings.manager.memory_query,
            )
            .w(200.),
        );
    }
    out.push(
        col()
            .w_full()
            .gap(8.)
            .pt(12.)
            .child(head)
            .child(field::group("memory-list", None, None, rows, theme)),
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

/// One skill: its name over what it does, then who it serves, Edit while it
/// can be edited (Close while its text is open), and its switch.
fn skill_row(ui: &super::Ui, theme: Theme, skill: &moxen_agent_data::settings::ManagedSkill) -> El {
    let t = theme.palette();
    let mut row_el = row()
        .key(format!("skill-{}-{}", skill.source, skill.folder))
        .w_full()
        .min_h(52.)
        .px(16.)
        .py(9.)
        .gap(12.)
        .items_center()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    text(skill.folder.clone())
                        .font(type_::CODE_UI)
                        .color(if skill.enabled { t.ink_1 } else { t.ink_2 })
                        .truncate(),
                )
                .children((!skill.description.is_empty()).then(|| {
                    text(skill.description.clone())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .truncate()
                })),
        );
    let quiet_button = |key: String, label: &str, words: &str| {
        button(
            row().h(26.).px(10.).items_center().radius(radius::SM),
            &key,
            label,
            t,
        )
        .fill(rune::Color::TRANSPARENT)
        .child(text(words.to_string()).font(type_::UI).color(t.ink_2))
    };
    let editing = ui
        .manager
        .skill_edit
        .as_ref()
        .is_some_and(|(source, folder)| source == &skill.source && folder == &skill.folder);
    if editing {
        row_el = row_el.child(
            quiet_button(
                format!("skill-{}-close", skill.folder),
                "Close",
                language::desktop("Close", "Cerrar"),
            )
            .on_press(move |s: &mut State| {
                s.settings.manager.skill_edit = None;
            }),
        );
    } else if skill.editable {
        let (source, folder) = (skill.source.clone(), skill.folder.clone());
        row_el = row_el.child(
            quiet_button(
                format!("skill-{}-edit", skill.folder),
                &format!("Edit {}", skill.folder),
                language::desktop("Edit", "Editar"),
            )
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
            }),
        );
    }
    let enabled = skill.enabled;
    let (source, folder) = (skill.source.clone(), skill.folder.clone());
    let switch = rune_kit::Switch::new(enabled)
        .hide_label()
        .label(format!("Enable {}", skill.folder))
        .on_toggle(move |s: &mut State| {
            s.source
                .server_mut()
                .set_skill_enabled(None, &source, &folder, !enabled);
        });
    row_el.child(switch.build(&moxen_ui::kit::kit(theme)))
}

/// One memory: its name over its description, and on the right where it
/// lives; the whole row opens the memory's text under it.
fn memory_row(
    source: &dyn ThreadSource,
    ui: &super::Ui,
    theme: Theme,
    memory: &moxen_agent_data::settings::MemoryEntry,
) -> El {
    let t = theme.palette();
    let key = format!("memory-{}", memory.name.replace('/', "-"));
    let open = ui.manager.memory_open.as_deref() == Some(memory.name.as_str());
    let scope = if memory.scope == "global" {
        language::desktop("Global", "Global")
    } else {
        language::desktop("Project", "Proyecto")
    };
    let line = row()
        .w_full()
        .min_h(52.)
        .px(16.)
        .py(9.)
        .gap(16.)
        .items_center()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(
                    text(memory.name.clone())
                        .font(type_::CODE_UI)
                        .color(t.ink_1)
                        .truncate(),
                )
                .child(
                    text(memory.description.clone())
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .w_full()
                        .truncate(),
                ),
        )
        .child(text(scope).font(type_::SMALL).color(t.ink_3))
        .child(
            rune::icon(
                if open {
                    &moxen_ui::icons::DOWN
                } else {
                    &moxen_ui::icons::RIGHT
                },
                12.,
            )
            .color(t.ink_3),
        );
    let name = memory.name.clone();
    let head = button(line, &format!("{key}-toggle"), &memory.name, t)
        .radius(0.)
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
            col().w_full().px(16.).pb(12.).child(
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
