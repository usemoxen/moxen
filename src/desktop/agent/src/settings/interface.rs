//! The Interface page, regrouped as the v3 redesign draws it: the window's
//! look, the new-thread scene (the backdrop picked from preview tiles), text
//! and panels, and how often live data is read again.

use moxen_agent_data::{language, settings::Snapshot};
use moxen_ui::{Theme, field, tokens::type_};
use rune::{El, col, row, text};

use crate::State;

use super::render;

/// One row group: (setting key, the page's short description in English and
/// Spanish).
type Rows = &'static [(&'static str, &'static str, &'static str)];

const APPEARANCE: Rows = &[(
    "ui.theme",
    "The colours the terminal app draws in",
    "Los colores con los que se dibuja la app de terminal",
)];
const SCENE: Rows = &[(
    "ui.modelScenes",
    "Eases to the picked model's scene as you switch models",
    "Cambia a la escena del modelo elegido al cambiar de modelo",
)];
const TEXT: Rows = &[
    (
        "ui.language",
        "Menus, labels and messages. CLI output stays in English",
        "Menús, etiquetas y mensajes. La salida de la CLI sigue en inglés",
    ),
    (
        "ui.defaultSidePanel",
        "What it shows the first time in a session",
        "Lo que muestra la primera vez en una sesión",
    ),
    (
        "ui.hideBinaryDiffs",
        "Images and archives can only be shown as changed",
        "Imágenes y archivos solo pueden mostrarse como cambiados",
    ),
];
const REFRESH: Rows = &[
    (
        "ui.contextRefreshSeconds",
        "While the Context panel is open",
        "Mientras el panel de Contexto está abierto",
    ),
    (
        "ui.usageRefreshSeconds",
        "Reads every provider's quota windows",
        "Lee las ventanas de cuota de cada proveedor",
    ),
];
const KEYS: Rows = &[
    (
        "ui.keyPalette",
        "Opens the command palette",
        "Abre la paleta de comandos",
    ),
    (
        "ui.keyNewThread",
        "Starts a new thread",
        "Empieza un hilo nuevo",
    ),
    (
        "ui.keySidebar",
        "Shows or hides the thread list",
        "Muestra u oculta la lista de hilos",
    ),
    (
        "ui.keySettings",
        "Opens or closes Settings",
        "Abre o cierra Ajustes",
    ),
    (
        "ui.keyTasks",
        "Shows or hides the open thread's tasks",
        "Muestra u oculta las tareas del hilo",
    ),
    (
        "ui.keyExternalEditor",
        "Opens the draft in your editor; terminal only",
        "Abre el borrador en tu editor; solo en la terminal",
    ),
];
const BACKDROP: &str = "ui.backdrop";

pub fn view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let mut out = vec![];
    // The window's look and the terminal theme live on Theming.
    let mut scene = vec![];
    let backdrop_off = backdrop_value(snapshot).as_deref() == Some("off");
    if let Some(choice) = backdrop(s, snapshot, theme) {
        scene.extend(choice);
    }
    // A model's scene only shows on a backdrop that is drawn.
    if !backdrop_off {
        scene.extend(rows(s, snapshot, SCENE, theme, width, popups));
    }
    if !scene.is_empty() {
        out.push(titled(
            language::desktop("New thread scene", "Escena de un hilo nuevo"),
            None,
            field::group("interface-scene", None, None, scene, theme),
            theme,
        ));
    }
    let text_rows = rows(s, snapshot, TEXT, theme, width, popups);
    if !text_rows.is_empty() {
        out.push(titled(
            language::desktop("Text and panels", "Texto y paneles"),
            None,
            field::group("interface-text", None, None, text_rows, theme),
            theme,
        ));
    }
    let refresh = rows(s, snapshot, REFRESH, theme, width, popups);
    if !refresh.is_empty() {
        out.push(titled(
            language::desktop("Refresh", "Actualización"),
            Some(language::desktop(
                "How often live data is read again",
                "Cada cuánto se vuelven a leer los datos en vivo",
            )),
            field::group("interface-refresh", None, None, refresh, theme),
            theme,
        ));
    }
    let keys = rows(s, snapshot, KEYS, theme, width, popups);
    if !keys.is_empty() {
        out.push(titled(
            language::desktop("Keys", "Teclas"),
            Some(language::desktop(
                "mod is Cmd here and Ctrl in the terminal: mod+p, ctrl+shift+k",
                "mod es Cmd aquí y Ctrl en la terminal: mod+p, ctrl+shift+k",
            )),
            field::group("interface-keys", None, None, keys, theme),
            theme,
        ));
    }
    // A newer server's interface setting still gets its row.
    let known: Vec<&str> = [APPEARANCE, SCENE, TEXT, REFRESH, KEYS]
        .iter()
        .flat_map(|rows| rows.iter().map(|(key, ..)| *key))
        .chain([BACKDROP])
        .collect();
    let rest: Vec<El> = super::pages::page_rows(snapshot, "interface")
        .into_iter()
        .filter(|v| !known.contains(&v.key.as_str()))
        .flat_map(|v| {
            render::setting_row(
                s.source.server(),
                &s.settings,
                snapshot,
                v,
                theme,
                width,
                popups,
            )
        })
        .collect();
    if !rest.is_empty() {
        out.push(field::group("interface-more", None, None, rest, theme));
    }
    out
}

fn rows(
    s: &State,
    snapshot: &Snapshot,
    keys: Rows,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let mut out = vec![];
    for (key, en, es) in keys {
        if let Some(view) = snapshot.find(key).filter(|v| !v.hidden) {
            out.extend(render::setting_row_described(
                s.source.server(),
                &s.settings,
                snapshot,
                view,
                Some(&language::tr(language::desktop(en, es))),
                theme,
                width,
                popups,
            ));
        }
    }
    out
}

fn titled(title: &str, aside: Option<&str>, body: El, theme: Theme) -> El {
    let t = theme.palette();
    let mut head = row().w_full().items_center().gap(8.).px(4.).pt(8.).child(
        text(language::tr(title))
            .font(type_::SECTION)
            .color(t.ink_1),
    );
    if let Some(aside) = aside {
        head = head.child(text(language::tr(aside)).font(type_::SMALL).color(t.ink_3));
    }
    col().w_full().gap(8.).child(head).child(body)
}

/// The backdrop's current value, falling back to what applies when unset.
fn backdrop_value(snapshot: &Snapshot) -> Option<String> {
    let view = snapshot.find(BACKDROP).filter(|v| !v.hidden)?;
    Some(match &view.value {
        moxen_agent_data::settings::SettingValue::Unset => view
            .effective
            .as_ref()
            .map(|e| e.value.wire())
            .unwrap_or_else(|| view.default.wire()),
        value => value.wire(),
    })
}

/// The backdrop: three short choices on a segmented control, in a row like
/// every other setting's.
fn backdrop(s: &State, snapshot: &Snapshot, theme: Theme) -> Option<Vec<El>> {
    let t = theme.palette();
    let view = snapshot.find(BACKDROP).filter(|v| !v.hidden)?;
    let current = backdrop_value(snapshot).unwrap_or_default();
    let choices: Vec<(String, String)> = [
        ("animated", language::desktop("Animated", "Animado")),
        ("static", language::desktop("Still", "Quieto")),
        ("off", language::desktop("Off", "Apagado")),
    ]
    .iter()
    .map(|(value, words)| (value.to_string(), language::tr(words).to_string()))
    .collect();
    let key = view.key.clone();
    let id = render::row_key(&view.key);
    let control = field::segmented(
        &id,
        &view.label,
        &choices,
        &current,
        t,
        move |s: &mut State, value: &str| {
            s.settings.set(s.source.server_mut(), &key, value);
        },
    );
    let description = language::tr(language::desktop(
        "The scene behind the thread list and a new thread's composer",
        "La escena detrás de la lista de hilos y del compositor de un hilo nuevo",
    ));
    Some(vec![
        field::SettingRow {
            key: &id,
            label: &view.label,
            description: Some(&description),
            reset: render::reset_for(&id, &[view], t),
            applies: None,
            highlight: s.settings.hit.as_deref() == Some(view.key.as_str()),
        }
        .build(control, false, t),
    ])
}
