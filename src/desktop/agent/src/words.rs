//! The words the desktop's menus, pickers and palette say. Everything the TUI
//! catalogs already name reads from them (`language::message`, `language::tr`);
//! the desktop's own phrases live beside their Spanish in `language::desktop`,
//! so no screen hardcodes an English string that a catalog covers.

use moxen_agent_data::language;

pub fn tr(text: &str) -> String {
    language::tr(text).into_owned()
}

pub fn own(english: &'static str, spanish: &'static str) -> &'static str {
    language::desktop(english, spanish)
}

/// One TUI message by key, in the language the data crate resolved.
pub fn message(key: &'static str) -> &'static str {
    language::message(key)
}

/// One TUI message with its `{placeholder}`s filled.
pub fn fill(key: &'static str, values: &[(&str, &str)]) -> String {
    language::fill(key, values)
}

/// `mode_label` for an interaction mode id (`default`, `research`, …).
pub fn mode(id: &str) -> String {
    let label =
        moxen_agent_data::model::mode_label(&moxen_agent_data::model::INTERACTION_MODES, id);
    tr(&label)
}

/// What a mode does, in one line under its name.
pub fn mode_description(id: &str) -> &'static str {
    match id {
        "research" => own(
            "Researcher agents, a critic and a final report.",
            "Agentes investigadores, un crítico y un informe final.",
        ),
        "orchestrate" => own(
            "Breaks the request into tasks delegated to the model that fits each.",
            "Divide la petición en tareas delegadas al modelo que encaja en cada una.",
        ),
        "review" => own(
            "Reviews the branch's changes and reports findings.",
            "Revisa los cambios de la rama e informa de lo que encuentra.",
        ),
        _ => own(
            "Works the request in this thread.",
            "Trabaja la petición en este hilo.",
        ),
    }
}

/// The runtimes the composer offers, as `configschema.ts` names them.
pub const RUNTIME_MODES: [&str; 4] = [
    "approval-required",
    "auto-accept-edits",
    "auto",
    "full-access",
];

pub fn runtime_name(id: &str) -> String {
    let english = match id {
        "auto-accept-edits" => "Auto-accept edits",
        "auto" => "Auto",
        "full-access" => "Full access",
        _ => "Supervised",
    };
    tr(english)
}

pub fn runtime_description(id: &str) -> String {
    let english = match id {
        "auto-accept-edits" => "Reads and edits go through; commands still ask.",
        "auto" => "The provider judges each call (Moxen Harness: its command classifier).",
        "full-access" => "No prompts at all.",
        _ => "Ask before every edit and command.",
    };
    tr(english)
}

pub fn model_title() -> String {
    tr("Model")
}

pub fn effort_title() -> String {
    tr("Effort")
}

pub fn mode_title() -> &'static str {
    own("Mode", "Modo")
}

pub fn permission_title() -> String {
    tr("Permissions")
}

pub fn permission_question() -> &'static str {
    own(
        "How much may the agent do without asking?",
        "¿Cuánto puede hacer el agente sin preguntar?",
    )
}

pub fn search_models() -> &'static str {
    own("Search models", "Buscar modelos")
}

pub fn no_models() -> &'static str {
    own("No models match", "Ningún modelo coincide con")
}

pub fn answer_first() -> &'static str {
    own(
        "Answer the waiting request first",
        "Responde antes a la petición pendiente",
    )
}

pub fn ask_follow_up() -> &'static str {
    own("Ask a follow-up", "Pide un seguimiento")
}

pub fn send() -> &'static str {
    own("Send message", "Enviar mensaje")
}

pub fn attach() -> &'static str {
    own("Attach files", "Adjuntar archivos")
}

pub fn attach_failed() -> &'static str {
    own(
        "Could not attach files",
        "No se pudieron adjuntar los archivos",
    )
}

pub fn remove_file(name: &str) -> String {
    format!("{} {name}", own("Remove", "Quitar"))
}

pub fn improve() -> &'static str {
    own("Improve prompt", "Mejorar la indicación")
}

pub fn improve_note() -> &'static str {
    own(
        "Improve prompt · not connected yet",
        "Mejorar la indicación · sin conectar",
    )
}

pub fn copy_draft() -> &'static str {
    own("Copy draft", "Copiar borrador")
}

pub fn external_editor() -> &'static str {
    own("Open in external editor", "Abrir en el editor externo")
}

pub fn external_editor_note() -> &'static str {
    own(
        "Open in external editor · not connected yet",
        "Abrir en el editor externo · sin conectar",
    )
}

pub fn skills() -> &'static str {
    own("Skills", "Habilidades")
}

pub fn commands() -> &'static str {
    own("Commands", "Comandos")
}

pub fn no_matches() -> &'static str {
    own("No matches for", "Sin resultados para")
}

/// The palette.
pub fn palette_title() -> &'static str {
    own("Command palette", "Paleta de comandos")
}

pub fn palette_placeholder() -> &'static str {
    own(
        "Search threads, commands and settings",
        "Busca hilos, comandos y ajustes",
    )
}

pub fn palette_hint() -> &'static str {
    own(
        "Try a thread title, a project, or a word like “model”, “compact” or “theme”.",
        "Prueba con el título de un hilo, un proyecto o una palabra como «modelo», «compactar» o «tema».",
    )
}

pub fn nothing_matches(query: &str) -> String {
    if query.is_empty() {
        return own("Nothing here yet", "Aquí todavía no hay nada").to_string();
    }
    format!("{} “{query}”", no_matches())
}

pub fn all() -> &'static str {
    own("All", "Todos")
}

pub fn threads() -> &'static str {
    own("Threads", "Hilos")
}

pub fn settings_tab() -> &'static str {
    own("Settings", "Ajustes")
}

pub fn suggested() -> &'static str {
    own("Suggested", "Sugerido")
}

pub fn best_matches() -> &'static str {
    own("Best matches", "Mejores resultados")
}

pub fn help() -> &'static str {
    own("Help", "Ayuda")
}

pub fn doctor() -> &'static str {
    own("Doctor", "Doctor")
}

pub fn servers() -> &'static str {
    own("Servers", "Servidores")
}

pub fn search() -> &'static str {
    own("Search", "Buscar")
}

pub fn group_by_project() -> &'static str {
    own("Group by project", "Agrupar por proyecto")
}

pub fn filter_threads() -> &'static str {
    own("Filter threads", "Filtrar hilos")
}

pub fn any_project() -> &'static str {
    own("All projects", "Todos los proyectos")
}

pub fn any_status() -> &'static str {
    own("Any status", "Cualquier estado")
}

pub fn any_provider() -> &'static str {
    own("Any provider", "Cualquier proveedor")
}

pub fn status_label() -> &'static str {
    own("Status", "Estado")
}

/// The filter's project heading, singular like its neighbours.
pub fn project_label() -> &'static str {
    own("Project", "Proyecto")
}

pub fn provider_label() -> &'static str {
    own("Provider", "Proveedor")
}

pub fn running_label() -> &'static str {
    own("Running", "En marcha")
}

pub fn needs_you_label() -> &'static str {
    own("Needs you", "Te necesita")
}

pub fn done_label() -> &'static str {
    own("Done", "Terminado")
}

pub fn clear_filters() -> &'static str {
    own("Clear filters", "Quitar filtros")
}

pub fn no_thread_matches_filter() -> &'static str {
    own(
        "No thread matches the filter.",
        "Ningún hilo coincide con el filtro.",
    )
}

pub fn settled() -> &'static str {
    message("search.settled")
}

/// How many threads a section holds, beside the section's own name: the
/// sidebar's footer reads "Settled … 1360 threads" rather than a bare number.
pub fn thread_count(count: usize) -> String {
    if count == 1 {
        own("1 thread", "1 hilo").to_string()
    } else {
        format!("{count} {}", own("threads", "hilos"))
    }
}

pub fn needs_you() -> &'static str {
    own("Needs you", "Te necesita")
}

pub fn stopped() -> &'static str {
    own("Stopped", "Detenido")
}

pub fn research() -> &'static str {
    own("Research", "Investigación")
}

pub fn delegated(count: usize) -> String {
    if count == 1 {
        own("1 delegated", "1 delegada").to_string()
    } else {
        format!("{count} {}", own("delegated", "delegadas"))
    }
}

pub fn waiting_count(count: usize) -> String {
    format!("{count} {}", own("needs you", "necesitan respuesta"))
}

pub fn running_count(count: usize) -> String {
    format!("{count} {}", own("running", "en curso"))
}

pub fn settled_count(count: usize) -> String {
    format!("{count} {}", own("settled", "cerradas"))
}

pub fn settle_thread() -> &'static str {
    message("app.settle_thread_7401")
}

/// The settle button's own word, beside its glyph on a sidebar row.
pub fn settle() -> &'static str {
    own("Settle", "Cerrar")
}

pub fn unsettle() -> &'static str {
    own("Unsettle", "Reabrir")
}

pub fn unsettle_thread() -> &'static str {
    message("app.unsettle_thread_8bf3")
}

pub fn done_count(count: usize) -> String {
    format!("{count} {}", own("done", "terminadas"))
}

pub fn lets_start_a_thread() -> &'static str {
    own(". Let's start a thread", ". Empecemos un hilo")
}

pub fn recent_in(project: &str) -> String {
    format!("{} {}", own("Recent in", "Recientes en"), project)
}

pub fn still_up() -> &'static str {
    own("Still up", "Aún despierto")
}

pub fn good_morning() -> &'static str {
    own("Good morning", "Buenos días")
}

pub fn good_afternoon() -> &'static str {
    own("Good afternoon", "Buenas tardes")
}

pub fn good_evening() -> &'static str {
    own("Good evening", "Buenas noches")
}

pub fn new_worktree() -> &'static str {
    own("a new worktree", "un worktree nuevo")
}

/// The machine a live source's threads run on: the one this window is open
/// on, since it talks to this machine's server.
pub fn this_machine() -> &'static str {
    own("this machine", "esta máquina")
}

/// What the window says while it is opening the connection.
pub fn connecting() -> &'static str {
    own(
        "Connecting to the Moxen server",
        "Conectando con el servidor de Moxen",
    )
}

/// What it says when the connection cannot be made, with the fix beside it.
pub fn unreachable() -> &'static str {
    own(
        "Can't reach the Moxen server",
        "No se puede llegar al servidor de Moxen",
    )
}

pub fn retry() -> &'static str {
    own("Retry", "Reintentar")
}

pub fn the_checkout() -> &'static str {
    own("the checkout", "el checkout")
}

pub fn tab_to_switch() -> &'static str {
    own("to switch", "para cambiar")
}

pub fn confirm_again() -> &'static str {
    own(
        "Press ↵ again to confirm",
        "Pulsa ↵ otra vez para confirmar",
    )
}

pub fn review() -> &'static str {
    own("Review", "Revisar")
}

pub fn open_thread() -> &'static str {
    own("Open thread", "Abrir hilo")
}

pub fn open_setting() -> &'static str {
    own("Open setting", "Abrir ajuste")
}

pub fn run_command() -> &'static str {
    own("Run command", "Ejecutar comando")
}

pub fn results(count: usize) -> String {
    let word = if language::spanish() {
        if count == 1 {
            "resultado"
        } else {
            "resultados"
        }
    } else if count == 1 {
        "result"
    } else {
        "results"
    };
    format!("{count} {word}")
}

/// `New thread in Research`.
pub fn new_thread_in(mode: &str) -> String {
    let name = mode_name(mode);
    if language::spanish() {
        format!("Hilo nuevo en {name}")
    } else {
        format!("New thread in {name}")
    }
}

fn mode_name(mode: &str) -> String {
    self::mode(mode)
}

/// The approval row: `Review the Bash request`.
pub fn review_request(tool: &str) -> String {
    if language::spanish() {
        format!("Revisar la petición de {tool}")
    } else {
        format!("Review the {tool} request")
    }
}

pub fn panel(tab: &str) -> String {
    match tab {
        "diff" => tr("Diff"),
        "git" => tr("Git"),
        "context" => tr("Context"),
        "agents" => tr("Agents"),
        "background" => tr("Background"),
        _ => tab.to_string(),
    }
}

pub fn panel_toggle(name: String, open: bool) -> String {
    let key = if open { "panel.hide" } else { "panel.show" };
    language::fill(key, &[("{name}", &name)])
}

pub fn jump_hint(index: usize) -> String {
    if language::spanish() {
        format!("mensaje {}", index + 1)
    } else {
        format!("message {}", index + 1)
    }
}

pub fn jumped(index: usize) -> String {
    if language::spanish() {
        format!("Al mensaje {}", index + 1)
    } else {
        format!("Jumped to message {}", index + 1)
    }
}

pub fn no_thread_id() -> &'static str {
    own(
        "Search the thread first: its id comes from the search answer",
        "Busca el hilo primero: su id llega en la respuesta de búsqueda",
    )
}

pub fn no_project_path() -> &'static str {
    own(
        "The server has not read this checkout yet",
        "El servidor aún no ha leído esta copia de trabajo",
    )
}

pub fn no_branch() -> &'static str {
    own("This thread has no branch", "Este hilo no tiene rama")
}

pub fn dismiss() -> &'static str {
    own("Dismiss", "Descartar")
}

pub fn no_reply() -> &'static str {
    own(
        "No assistant message yet",
        "Todavía no hay respuesta del asistente",
    )
}

/// The modifier key the shortcuts are written with.
pub fn modifier() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    }
}
