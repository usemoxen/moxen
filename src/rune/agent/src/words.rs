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

pub fn no_prompts() -> &'static str {
    own("No prompts", "Sin preguntas")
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

pub fn improve() -> &'static str {
    own("Improve the prompt", "Mejorar la indicación")
}

pub fn copy_draft() -> &'static str {
    own("Copy the draft", "Copiar el borrador")
}

pub fn external_editor() -> &'static str {
    own("Open in external editor", "Abrir en el editor externo")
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
