//! The Interface page, regrouped as the v3 redesign draws it: the window's
//! look, the new-thread scene (the backdrop picked from preview tiles), text
//! and panels, and how often live data is read again.

use moxen_agent_data::{language, settings::Snapshot};
use moxen_ui::{
    Theme, field,
    tokens::{radius, type_},
};
use rune::{El, col, el, row, text};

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
    let appearance = rows(s, snapshot, APPEARANCE, theme, width, popups);
    out.push(titled(
        language::desktop("Appearance", "Apariencia"),
        None,
        col()
            .w_full()
            .gap(10.)
            .child(super::pages::look_cards(s, theme))
            .children(
                (!appearance.is_empty())
                    .then(|| field::group("interface-appearance", None, None, appearance, theme)),
            ),
        theme,
    ));
    let mut scene = vec![];
    if let Some(tiles) = backdrop(snapshot, theme) {
        scene.push(tiles);
    }
    scene.extend(rows(s, snapshot, SCENE, theme, width, popups));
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

/// The backdrop, picked from three preview tiles: what each one looks like,
/// its name and what it does.
fn backdrop(snapshot: &Snapshot, theme: Theme) -> Option<El> {
    let t = theme.palette();
    let view = snapshot.find(BACKDROP).filter(|v| !v.hidden)?;
    let current = match &view.value {
        moxen_agent_data::settings::SettingValue::Unset => view
            .effective
            .as_ref()
            .map(|e| e.value.wire())
            .unwrap_or_else(|| view.default.wire()),
        value => value.wire(),
    };
    let tiles = [
        (
            "animated",
            language::desktop("Animated", "Animado"),
            language::desktop("Moves gently", "Se mueve suave"),
        ),
        (
            "static",
            language::desktop("Still", "Quieto"),
            language::desktop("Drawn once", "Se dibuja una vez"),
        ),
        (
            "off",
            language::desktop("Off", "Apagado"),
            language::desktop("Plain canvas", "Lienzo liso"),
        ),
    ];
    let mut strip = row().w_full().gap(10.);
    for (value, name, what) in tiles {
        let chosen = current == value;
        let lit = value != "off";
        // The scene's own tones: the canvas with the accent glow the
        // backdrop paints, or the bare canvas.
        let mut preview = row()
            .w_full()
            .h(64.)
            .items_center()
            .justify_center()
            .fill(t.surface_canvas);
        if lit {
            preview = preview.linear_gradient(
                0.35,
                [
                    (0., t.surface_canvas),
                    (0.6, t.accent_soft),
                    (1., t.surface_raised_2),
                ],
            );
        }
        preview = preview.child(
            el().w(120.)
                .h(10.)
                .radius(radius::FULL)
                .fill(t.surface_raised_2)
                .border_sides([1., 1., 1., 1.], t.line_2),
        );
        let key = view.key.clone();
        let pick = value.to_string();
        strip = strip.child(
            moxen_ui::controls::button(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .padding(if chosen { 2. } else { 1. })
                    .radius(radius::MD + 2.)
                    .fill(if chosen { t.accent } else { t.line_1 }),
                &format!("backdrop-{value}"),
                name,
                t,
            )
            .checked(chosen)
            .on_press(move |s: &mut State| {
                s.settings.set(s.source.server_mut(), &key, &pick);
            })
            .child(
                col()
                    .w_full()
                    .radius(radius::MD)
                    .clip_rounded(radius::MD)
                    .child(preview)
                    .child(
                        row()
                            .w_full()
                            .px(12.)
                            .py(8.)
                            .items_center()
                            .fill(t.surface_raised)
                            .child(
                                text(language::tr(name))
                                    .font(type_::UI_MEDIUM)
                                    .color(t.ink_1),
                            )
                            .child(el().grow(1.))
                            .child(text(language::tr(what)).font(type_::SMALL).color(t.ink_3)),
                    ),
            ),
        );
    }
    Some(
        col()
            .key("setting-ui-backdrop")
            .w_full()
            .gap(10.)
            .px(16.)
            .py(12.)
            .child(
                col()
                    .gap(2.)
                    .child(
                        text(view.label.clone())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    )
                    .child(
                        text(language::tr(language::desktop(
                            "The scene behind the thread list and a new thread's composer",
                            "La escena detrás de la lista de hilos y del compositor de un hilo nuevo",
                        )))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                    ),
            )
            .child(strip),
    )
}
