//! The New threads (`defaults`) page, designed as a native desktop screen
//! matching `opus/screenshots/settings-defaults-dark.png` and v3 Settings:
//! a Model card (Provider, Model, Effort), a 2×2 Permissions radio-card grid,
//! and a Starting a thread card (Mode + Thread environment segmented controls).

use moxen_agent_data::{
    language,
    settings::{SettingValue, SettingView, Snapshot},
};
use moxen_ui::{Theme, field, tokens::type_};
use rune::{El, col, row, text};

use crate::State;

use super::render;

const PROVIDER: &str = "provider";
const MODEL: &str = "model";
const SPEED: &str = "speedMode";
const EFFORT: &str = "thinkingEffort";
const RUNTIME: &str = "runtimeMode";
const INTERACTION: &str = "interactionMode";
const ENV_MODE: &str = "threadEnvMode";

const KNOWN: [&str; 7] = [
    PROVIDER,
    MODEL,
    SPEED,
    EFFORT,
    RUNTIME,
    INTERACTION,
    ENV_MODE,
];

pub fn view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> Vec<El> {
    let ui = &s.settings;
    let mut out = vec![];

    // 1. Model card
    let mut model_rows = vec![];
    for key in [PROVIDER, MODEL, SPEED, EFFORT] {
        if let Some(v) = visible_setting(snapshot, key) {
            model_rows.extend(render::setting_row(
                s.source.server(),
                ui,
                snapshot,
                v,
                theme,
                width,
                popups,
            ));
        }
    }
    // The model row picks provider, model and effort in one pill, so it
    // needs no "Model" heading over it; anything else keeps one.
    if model_rows.len() > 1 {
        out.push(titled(
            language::desktop("Model", "Modelo"),
            field::group("defaults-model", None, None, model_rows, theme),
            theme,
        ));
    } else if !model_rows.is_empty() {
        out.push(field::group(
            "defaults-model",
            None,
            None,
            model_rows,
            theme,
        ));
    }

    // 2. Permissions 2×2 radio cards
    if let Some(v) = visible_setting(snapshot, RUNTIME) {
        out.push(permissions_section(v, theme));
    }

    // 3. Starting a thread card
    let mut start_rows = vec![];
    if let Some(v) = visible_setting(snapshot, INTERACTION) {
        start_rows.extend(segmented_setting(
            ui,
            snapshot,
            v,
            language::desktop("Start in", "Empezar en"),
            language::desktop(
                "Research and Orchestrate delegate work to other threads",
                "Research y Orchestrate delegan trabajo a otros hilos",
            ),
            &[
                ("default".into(), language::desktop("Build", "Build").into()),
                (
                    "research".into(),
                    language::desktop("Research", "Research").into(),
                ),
                (
                    "orchestrate".into(),
                    language::desktop("Orchestrate", "Orchestrate").into(),
                ),
            ],
            theme,
        ));
    }
    if let Some(v) = visible_setting(snapshot, ENV_MODE) {
        start_rows.extend(segmented_setting(
            ui,
            snapshot,
            v,
            language::desktop("Thread environment", "Entorno del hilo"),
            language::desktop(
                "Where new project threads start by default",
                "Dónde empiezan por defecto los hilos nuevos de un proyecto",
            ),
            &[
                (
                    "local".into(),
                    language::desktop("Project checkout", "Copia local").into(),
                ),
                (
                    "worktree".into(),
                    language::desktop("New worktree", "Nuevo worktree").into(),
                ),
            ],
            theme,
        ));
    }
    if !start_rows.is_empty() {
        out.push(titled(
            language::desktop("Starting a thread", "Al iniciar un hilo"),
            field::group("defaults-starting", None, None, start_rows, theme),
            theme,
        ));
    }

    // Any future server setting filed under `defaults` still renders below.
    let rest: Vec<&SettingView> = super::pages::page_rows(snapshot, "defaults")
        .into_iter()
        .filter(|v| !KNOWN.contains(&v.key.as_str()))
        .collect();
    if !rest.is_empty() {
        let mut rows = vec![];
        for v in rest {
            rows.extend(render::setting_row(
                s.source.server(),
                ui,
                snapshot,
                v,
                theme,
                width,
                popups,
            ));
        }
        out.push(field::group("defaults-more", None, None, rows, theme));
    }
    out
}

fn visible_setting<'a>(snapshot: &'a Snapshot, key: &str) -> Option<&'a SettingView> {
    snapshot.find(key).filter(|v| !v.hidden)
}

fn current_wire(view: &SettingView) -> String {
    match (&view.value, &view.effective) {
        (SettingValue::Unset, Some(effective)) => effective.value.wire(),
        (SettingValue::Unset, None) => view.default.wire(),
        (value, _) => value.wire(),
    }
}

fn permissions_section(view: &SettingView, theme: Theme) -> El {
    let t = theme.palette();
    let current = current_wire(view);
    let key = view.key.clone();
    let cards: [(&str, &str, &str, Option<&str>); 4] = [
        (
            "approval-required",
            language::desktop("Supervised", "Supervisado"),
            language::desktop(
                "Ask before every edit and command.",
                "Pide permiso antes de cada edición o comando.",
            ),
            None,
        ),
        (
            "auto-accept-edits",
            language::desktop("Auto-accept edits", "Autoaceptar ediciones"),
            language::desktop(
                "Reads and edits go through; commands still ask.",
                "Lecturas y ediciones pasan; los comandos preguntan.",
            ),
            None,
        ),
        (
            "auto",
            language::desktop("Auto", "Automático"),
            language::desktop(
                "The provider judges each call.",
                "El proveedor valora cada llamada.",
            ),
            None,
        ),
        (
            "full-access",
            language::desktop("Full access", "Acceso total"),
            language::desktop("No prompts at all.", "Sin confirmaciones."),
            Some(language::desktop("No prompts", "Sin avisos")),
        ),
    ];
    let make = |(val, title, desc, tag): (&str, &str, &str, Option<&str>)| {
        let k = key.clone();
        let v = val.to_string();
        col().grow(1.).min_w(0.).child(field::radio_card_tagged(
            &format!("perm-card-{val}"),
            title,
            desc,
            tag,
            current == val,
            t,
            move |s: &mut State| {
                s.settings.set(s.source.server_mut(), &k, &v);
            },
        ))
    };
    let grid = col()
        .key(render::row_key(&view.key))
        .w_full()
        .gap(8.)
        .child(row().w_full().gap(8.).child(make(cards[0])).child(make(cards[1])))
        .child(row().w_full().gap(8.).child(make(cards[2])).child(make(cards[3])))
        .child(
            text(language::desktop(
                "A provider's own Permissions setting wins over this. Each provider maps the mode onto its own native one.",
                "El ajuste de permisos de cada proveedor prevalece sobre este.",
            ))
            .font(type_::SMALL)
            .color(t.ink_3)
            .pl(4.)
            .pt(2.)
            .w_full()
            .wrap(),
        );
    titled(language::desktop("Permissions", "Permisos"), grid, theme)
}

fn segmented_setting(
    ui: &super::Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    label: &str,
    description: &str,
    options: &[(String, String)],
    theme: Theme,
) -> Vec<El> {
    let t = theme.palette();
    let key = view.key.clone();
    let current = current_wire(view);
    let control = field::segmented(
        &render::row_key(&view.key),
        label,
        options,
        &current,
        t,
        move |s: &mut State, value: &str| {
            s.settings.set(s.source.server_mut(), &key, value);
        },
    );
    if !view.visible(snapshot) {
        return vec![];
    }
    let applies = view.applies_at.map(super::labels::applies);
    let id = render::row_key(&view.key);
    let mut rows = vec![
        field::SettingRow {
            key: &id,
            label,
            description: Some(description),
            reset: render::reset_for(&id, &[view], t),
            applies: applies.as_deref(),
            highlight: ui.hit.as_deref() == Some(view.key.as_str()),
        }
        .build(control, false, t),
    ];
    if let Some(error) = ui.errors.get(&view.key) {
        rows.push(field::inline_notice(&format!("{id}-error"), error, true, t));
    }
    rows
}

fn titled(title: &str, body: El, theme: Theme) -> El {
    let t = theme.palette();
    let head = row()
        .w_full()
        .items_center()
        .px(4.)
        .pt(8.)
        .child(text(title).font(type_::SECTION).color(t.ink_1));
    col().w_full().gap(8.).child(head).child(body)
}
