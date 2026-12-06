//! The transcript's words. Like every other desktop screen they go through
//! `words::own`, so each phrase carries its Spanish beside it and the
//! catalogs stay the one source of the language.

use crate::words::own;

pub fn ran() -> &'static str {
    own("Ran", "Ejecutó")
}

pub fn read() -> &'static str {
    own("Read", "Leyó")
}

pub fn searched() -> &'static str {
    own("Searched", "Buscó")
}

pub fn edited() -> &'static str {
    own("Edited", "Editó")
}

pub fn created() -> &'static str {
    own("Created", "Creó")
}

pub fn thought() -> &'static str {
    own("Thought", "Pensó")
}

pub fn working() -> &'static str {
    own("Working", "Trabajando")
}

pub fn stopped() -> &'static str {
    own("Stopped", "Detenido")
}

pub fn waiting_for_you() -> &'static str {
    own("Waiting for you", "Esperándote")
}

pub fn jump() -> &'static str {
    own("Jump to latest", "Ir a lo último")
}

pub fn loading() -> &'static str {
    own("Loading the thread", "Cargando el hilo")
}

pub fn empty_title() -> &'static str {
    own("Nothing here yet", "Aquí todavía no hay nada")
}

pub fn empty_body() -> &'static str {
    own(
        "Ask below to start this thread.",
        "Pregunta abajo para empezar este hilo.",
    )
}

pub fn attached(count: usize) -> String {
    let english = if count == 1 {
        "1 image".to_string()
    } else {
        format!("{count} images")
    };
    let spanish = if count == 1 {
        "1 imagen".to_string()
    } else {
        format!("{count} imágenes")
    };
    translate(english, spanish)
}

pub fn paused_for_approval() -> &'static str {
    own(
        "Paused for your approval",
        "En pausa esperando tu aprobación",
    )
}

pub fn review_below() -> &'static str {
    own("Review below", "Revisar abajo")
}

pub fn paused_for_answer() -> &'static str {
    own("Paused for your answer", "En pausa esperando tu respuesta")
}

pub fn dismiss_question() -> &'static str {
    own("Dismiss the question", "Descartar la pregunta")
}

pub fn carry_on() -> &'static str {
    own("Continue", "Continuar")
}

pub fn answer_yourself() -> &'static str {
    own("Type an answer of your own", "Escribe tu propia respuesta")
}

/// The keys the question card answers to, as its foot spells them out.
pub fn question_hint(multi: bool, many: bool) -> &'static str {
    match (multi, many) {
        (false, false) => own(
            "↑↓ to move · ↵ to pick · 1–9 to answer · esc to dismiss",
            "↑↓ para moverte · ↵ para elegir · 1–9 para responder · esc para descartar",
        ),
        (false, true) => own(
            "↑↓ to move · ↵ to pick · ←→ between questions · esc to dismiss",
            "↑↓ para moverte · ↵ para elegir · ←→ entre preguntas · esc para descartar",
        ),
        (true, _) => own(
            "↑↓ to move · ↵ to toggle · Continue sends what is picked · esc to dismiss",
            "↑↓ para moverte · ↵ para marcar · Continuar envía lo marcado · esc para descartar",
        ),
    }
}

pub fn send_answer() -> &'static str {
    own("Send", "Enviar")
}

pub fn stopped_title() -> &'static str {
    own(
        "The run stopped before it finished",
        "La ejecución se detuvo antes de terminar",
    )
}

pub fn retry() -> &'static str {
    own("Retry this turn", "Reintentar este turno")
}

pub fn switch_model() -> &'static str {
    own("Switch model…", "Cambiar de modelo…")
}

pub fn copy_error() -> &'static str {
    own("Copy error", "Copiar el error")
}

pub fn plan_proposed() -> &'static str {
    own("Proposed a plan", "Propuesta de plan")
}

pub fn plan_started() -> &'static str {
    own("Plan, work started", "Plan, trabajo empezado")
}

pub fn handoff_title() -> &'static str {
    own(
        "Handed off to a fresh context",
        "Traspasado a un contexto nuevo",
    )
}

pub fn background_title() -> &'static str {
    own(
        "Continued after the background tasks settled",
        "Continuado al terminar las tareas en segundo plano",
    )
}

pub fn protection_title() -> &'static str {
    own(
        "Shared usage is nearly exhausted",
        "El uso compartido está casi agotado",
    )
}

pub fn limit_title() -> &'static str {
    own(
        "The usage limit stopped the turn",
        "El límite de uso detuvo el turno",
    )
}

pub fn instructions_title() -> &'static str {
    own(
        "Runtime instructions were updated",
        "Se actualizaron las instrucciones de ejecución",
    )
}

/// `Session limit · resets 4:40am`, from what the provider reported.
pub fn fresh(label: &str, resets_at: &str) -> String {
    if resets_at.is_empty() {
        return format!("{} {}", label, own("is exhausted", "está agotado"));
    }
    translate(
        format!("{label} limit · resets {resets_at}"),
        format!("límite de {label} · se restablece a las {resets_at}"),
    )
}

pub fn resets(at: &str) -> String {
    translate(format!("Resets {at}"), format!("Se restablece a las {at}"))
}

pub fn tasks_settled(count: usize) -> String {
    let english = if count == 1 {
        "1 delegated task settled".to_string()
    } else {
        format!("{count} delegated tasks settled")
    };
    let spanish = if count == 1 {
        "1 tarea delegada terminada".to_string()
    } else {
        format!("{count} tareas delegadas terminadas")
    };
    translate(english, spanish)
}

pub fn files_changed(count: i64) -> String {
    translate(format!("{count} files"), format!("{count} archivos"))
}

pub fn show_all(lines: usize) -> String {
    translate(
        format!("Show all {lines} lines"),
        format!("Mostrar las {lines} líneas"),
    )
}

pub fn compacted_auto() -> &'static str {
    own("the provider's own call", "lo decidió el proveedor")
}

pub fn compacted_asked() -> &'static str {
    own("asked for", "a petición")
}

pub fn compacted_handoff() -> &'static str {
    own("handed off", "traspasada")
}

pub fn compacted_tokens(before: &str, after: &str) -> String {
    translate(
        format!("{before} → {after} tokens"),
        format!("{before} → {after} tokens"),
    )
}

pub fn show_summary() -> &'static str {
    own("Show all", "Mostrar todo")
}

pub fn compacted_open() -> &'static str {
    own(
        "Open the thread it carried on in",
        "Abrir el hilo en el que siguió",
    )
}

pub fn collapse() -> &'static str {
    own("Collapse", "Contraer")
}

pub fn copy() -> &'static str {
    own("Copy", "Copiar")
}

pub fn one_file() -> &'static str {
    own("Read 1 file", "Leyó 1 archivo")
}

pub fn read_files(count: usize) -> String {
    translate(
        format!("Read {count} files"),
        format!("Leyó {count} archivos"),
    )
}

pub fn searched_once() -> &'static str {
    own("searched once", "buscó una vez")
}

pub fn searched_twice() -> &'static str {
    own("searched twice", "buscó dos veces")
}

pub fn searched_times(count: usize) -> String {
    translate(
        format!("searched {count} times"),
        format!("buscó {count} veces"),
    )
}

pub fn edited_one() -> &'static str {
    own("edited 1 file", "editó 1 archivo")
}

pub fn edited_files(count: usize) -> String {
    translate(
        format!("edited {count} files"),
        format!("editó {count} archivos"),
    )
}

pub fn created_one() -> &'static str {
    own("created 1 file", "creó 1 archivo")
}

pub fn created_files(count: usize) -> String {
    translate(
        format!("created {count} files"),
        format!("creó {count} archivos"),
    )
}

pub fn ran_one() -> &'static str {
    own("ran a command", "ejecutó un comando")
}

pub fn ran_commands(count: usize) -> String {
    translate(
        format!("ran {count} commands"),
        format!("ejecutó {count} comandos"),
    )
}

pub fn thought_once() -> &'static str {
    own("thought once", "pensó una vez")
}

pub fn thought_for(took: &str) -> String {
    translate(
        format!("thought for {took}"),
        format!("pensó durante {took}"),
    )
}

pub fn called_one() -> &'static str {
    own("called a tool", "llamó a una herramienta")
}

pub fn called_tools(count: usize) -> String {
    translate(
        format!("called {count} tools"),
        format!("llamó a {count} herramientas"),
    )
}

/// The approval dock's heading, by the tool that asks.
pub fn run_this_command() -> &'static str {
    own("Run this command?", "¿Ejecutar este comando?")
}

pub fn allow_tool(tool: &str) -> String {
    translate(format!("Allow {tool}?"), format!("¿Permitir {tool}?"))
}

pub fn supervised() -> &'static str {
    own("Supervised", "Supervisado")
}

pub fn asked_ago(when: &str) -> String {
    if when == "now" {
        return own("asked just now", "preguntado ahora mismo").to_string();
    }
    translate(
        format!("asked {when} ago"),
        format!("preguntado hace {when}"),
    )
}

pub fn allow_once() -> &'static str {
    own("Allow once", "Permitir una vez")
}

pub fn allow_session() -> &'static str {
    own("Allow for this session", "Permitir en esta sesión")
}

pub fn deny() -> &'static str {
    own("Deny", "Denegar")
}

pub fn approved(decision: &str) -> String {
    translate(
        format!("{decision} · the server starts the command"),
        format!("{decision} · el servidor ejecuta el comando"),
    )
}

pub fn denied() -> &'static str {
    own(
        "Denied · the agent is told why it cannot run this",
        "Denegado · se le dice al agente por qué no puede ejecutarlo",
    )
}

pub fn read_after_step() -> &'static str {
    own(
        "read after the current step",
        "se lee después del paso actual",
    )
}

pub fn context_share() -> &'static str {
    own("Context used", "Contexto usado")
}

/// A window whose size the server has not reported: the tokens it holds, and
/// no share to draw.
pub fn tokens_in_context(count: &str) -> String {
    format!("{count} {}", own("tokens in context", "tokens en contexto"))
}

pub fn uncommitted(count: usize) -> String {
    translate(
        format!("{count} uncommitted"),
        format!("{count} sin confirmar"),
    )
}

pub fn stop() -> &'static str {
    own("Stop the agent", "Detener el agente")
}

pub fn steer() -> &'static str {
    own(
        "Steer the agent. It reads this after the current step.",
        "Guía al agente. Lo lee después del paso actual.",
    )
}

/// A phrase built around a name or a count picks the language here: the
/// catalogs only carry fixed strings.
fn translate(english: String, spanish: String) -> String {
    if moxen_agent_data::language::spanish() {
        spanish
    } else {
        english
    }
}

/// A picture the agent read, before the server has sent it.
pub fn picture_loading() -> &'static str {
    crate::words::own("Loading the picture…", "Cargando la imagen…")
}

/// A picture whose bytes did not decode.
pub fn picture_unreadable() -> &'static str {
    crate::words::own(
        "The picture could not be shown.",
        "No se pudo mostrar la imagen.",
    )
}

/// A finished turn's folded work, with its time: "Worked for 7m 24s".
pub fn worked_for() -> &'static str {
    crate::words::own("Worked for", "Trabajó durante")
}

/// A finished turn's folded work when its time is unknown.
pub fn worked() -> &'static str {
    crate::words::own("Worked", "Trabajó")
}

/// How many tool steps a folded turn holds.
pub fn steps(count: usize) -> String {
    match (count, crate::language::spanish()) {
        (1, false) => "1 step".to_string(),
        (n, false) => format!("{n} steps"),
        (1, true) => "1 paso".to_string(),
        (n, true) => format!("{n} pasos"),
    }
}
