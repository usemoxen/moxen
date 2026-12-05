//! The Moxen Harness's model servers, drawn as the v3 redesign does: one card
//! per server with its address, API format, requests at once and where its
//! key lives, an amber strip when the key variable is missing, and an
//! aligned table of its models (context, longest reply, images, efforts).
//! Editing still opens the list editor, on that server.

use moxen_agent_data::{
    language,
    settings::{ListFieldValue, ListItem, SettingKind, SettingValue, SettingView, Snapshot},
};
use moxen_ui::{
    Theme, field, icons,
    tokens::{radius, type_},
};
use rune::{El, col, el, icon, row, text};

use crate::State;

use super::{labels, listeditor};

pub const PROFILES: &str = "providers.harness.profiles";

/// The models table's fixed columns, so the tables line up across cards.
const CONTEXT: f32 = 90.;
const REPLY: f32 = 110.;
const IMAGES: f32 = 70.;
const EFFORTS: f32 = 170.;

fn field<'a>(fields: &'a [ListFieldValue], path: &str) -> Option<&'a ListFieldValue> {
    fields.iter().find(|f| f.path == path)
}

/// A field's value, or the value in force for it.
fn value(fields: &[ListFieldValue], path: &str) -> Option<SettingValue> {
    let f = field(fields, path)?;
    match &f.value {
        SettingValue::Unset => f
            .effective
            .as_ref()
            .map(|e| e.value.clone())
            .filter(|v| *v != SettingValue::Unset),
        v => Some(v.clone()),
    }
    .filter(|v| !v.wire().is_empty())
}

fn tokens(v: Option<SettingValue>) -> String {
    match v {
        Some(SettingValue::Number(n)) => labels::number(n, true),
        Some(other) => other.wire(),
        None => "—".into(),
    }
}

pub fn view(s: &State, theme: Theme, snapshot: &Snapshot) -> Option<El> {
    let t = theme.palette();
    let view: &SettingView = snapshot.find(PROFILES)?;
    let formats: Vec<(String, String)> = match &view.kind {
        SettingKind::List(schema) => schema
            .fields
            .iter()
            .find(|f| f.path == "apiFormat")
            .map(|f| match &f.kind {
                moxen_agent_data::settings::FieldKind::Enum(choices) => choices
                    .iter()
                    .map(|c| (c.value.clone(), c.label.clone()))
                    .collect(),
                _ => vec![],
            })
            .unwrap_or_default(),
        _ => vec![],
    };
    let models: usize = view
        .items
        .iter()
        .map(|item| field(&item.fields, "models").map_or(0, |f| f.items.len()))
        .sum();
    let spanish = language::spanish();
    let count = if spanish {
        format!(
            "{} {} · {models} {}",
            view.items.len(),
            if view.items.len() == 1 {
                "servidor"
            } else {
                "servidores"
            },
            if models == 1 { "modelo" } else { "modelos" }
        )
    } else {
        format!(
            "{} {} · {models} {}",
            view.items.len(),
            if view.items.len() == 1 {
                "server"
            } else {
                "servers"
            },
            if models == 1 { "model" } else { "models" }
        )
    };
    let add = field::secondary_button(
        "harness-add-server",
        if spanish {
            "Añadir servidor"
        } else {
            "Add server"
        },
        theme,
    )
    .on_press(|s: &mut State| {
        s.settings.list = Some(listeditor::ListUi::new(PROFILES.to_string()));
        s.settings.add = Some(listeditor::Add::Profile(Default::default()));
    });
    let head = row()
        .w_full()
        .items_center()
        .gap(10.)
        .px(4.)
        .pt(8.)
        .child(
            text(language::tr(language::desktop(
                "Model servers",
                "Servidores de modelos",
            )))
            .font(type_::SECTION)
            .color(t.ink_1),
        )
        .child(text(count).font(type_::SMALL).color(t.ink_3))
        .child(el().grow(1.))
        .child(add);
    let mut out = col().key("harness-servers").w_full().gap(10.).child(head);
    if view.items.is_empty() {
        out = out.child(field::group(
            "harness-servers-empty",
            None,
            None,
            vec![
                row().px(16.).py(14.).child(
                    text(language::tr(language::desktop(
                        "No model servers yet: add llama.cpp, vLLM, Ollama or a hosted API.",
                        "Aún no hay servidores: añade llama.cpp, vLLM, Ollama o una API alojada.",
                    )))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
            ],
            theme,
        ));
    }
    for item in &view.items {
        out = out.child(server_card(s, item, &formats, theme));
    }
    Some(out)
}

fn server_card(s: &State, item: &ListItem, formats: &[(String, String)], theme: Theme) -> El {
    let _ = s;
    let t = theme.palette();
    let spanish = language::spanish();
    let label = value(&item.fields, "label").map_or(item.title.clone(), |v| v.wire());
    let mut title = row()
        .items_center()
        .gap(8.)
        .child(text(label.clone()).font(type_::UI_MEDIUM).color(t.ink_1));
    if label != item.id {
        title = title.child(text(item.id.clone()).font(type_::CODE_UI).color(t.ink_3));
    }
    let mut facts = row().items_center().gap(16.);
    if let Some(url) = value(&item.fields, "baseUrl") {
        facts = facts.child(
            text(url.wire())
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .truncate(),
        );
    }
    if let Some(format) = value(&item.fields, "apiFormat") {
        let raw = format.wire();
        let words = formats
            .iter()
            .find(|(v, _)| *v == raw)
            .map_or(raw.clone(), |(_, l)| l.clone());
        facts = facts.child(text(words).font(type_::SMALL).color(t.ink_3));
    }
    if let Some(SettingValue::Number(n)) = value(&item.fields, "slots") {
        let n = n as i64;
        facts = facts.child(
            text(match (spanish, n) {
                (true, 1) => "1 petición a la vez".to_string(),
                (true, n) => format!("{n} peticiones a la vez"),
                (false, 1) => "1 request at a time".to_string(),
                (false, n) => format!("{n} requests at once"),
            })
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    }
    // Where the key lives: the keychain, an environment variable, or none.
    let key = value(&item.fields, "apiKey");
    let env = value(&item.fields, "apiKeyEnv");
    let key_words = match (&key, &env) {
        (Some(_), _) => {
            if spanish {
                "Clave en el Llavero".to_string()
            } else {
                "Key in Keychain".to_string()
            }
        }
        (None, Some(var)) => format!(
            "{} ${}",
            if spanish { "Clave de" } else { "Key from" },
            var.wire()
        ),
        (None, None) => if spanish { "Sin clave" } else { "No key" }.to_string(),
    };
    facts = facts.child(
        row()
            .items_center()
            .gap(5.)
            .child(icon(&icons::LOCK, 11.).color(t.ink_3))
            .child(text(key_words).font(type_::SMALL).color(t.ink_3)),
    );
    let id = item.id.clone();
    let edit = moxen_ui::controls::button(
        row()
            .h(28.)
            .px(8.)
            .gap(4.)
            .items_center()
            .radius(radius::SM),
        &format!("harness-server-{}-edit", item.id),
        &format!("Edit {label}"),
        t,
    )
    .on_press(move |s: &mut State| {
        s.settings.list = Some(listeditor::ListUi {
            key: PROFILES.to_string(),
            open: Some(id.clone()),
        });
    })
    .child(
        text(if spanish { "Editar" } else { "Edit" })
            .font(type_::UI)
            .color(t.ink_2),
    )
    .child(icon(&icons::RIGHT, 11.).color(t.ink_3));
    let mut card = col().w_full().child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .px(16.)
            .py(12.)
            .child(col().grow(1.).min_w(0.).gap(4.).child(title).child(facts))
            .child(edit),
    );
    if let Some(problem) = &item.status {
        card = card.child(
            row()
                .w_full()
                .items_center()
                .gap(8.)
                .px(16.)
                .py(9.)
                .fill(t.state_wait_soft)
                .child(icon(&icons::ALERT, 13.).color(t.state_wait))
                .child(
                    text(problem.clone())
                        .font(type_::SMALL)
                        .color(t.state_wait_ink),
                ),
        );
    }
    let models = field(&item.fields, "models")
        .map(|f| f.items.as_slice())
        .unwrap_or_default();
    if !models.is_empty() {
        let cell = |words: &str, w: f32, end: bool| {
            let mut el = text(words.to_string())
                .font(type_::SMALL)
                .color(t.ink_3)
                .w(w)
                .min_w(w);
            if end {
                el = el.align(rune::Align::End);
            }
            el
        };
        let heading = row()
            .w_full()
            .h(32.)
            .px(16.)
            .gap(16.)
            .items_center()
            .fill(t.surface_sunk)
            .border_sides([1., 0., 0., 0.], t.line_1)
            .child(
                text(language::tr(language::desktop("Model", "Modelo")))
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.),
            )
            .child(cell(
                language::desktop("Context", "Contexto"),
                CONTEXT,
                true,
            ))
            .child(cell(
                language::desktop("Longest reply", "Respuesta máx."),
                REPLY,
                true,
            ))
            .child(cell(language::desktop("Images", "Imágenes"), IMAGES, false))
            .child(cell(
                language::desktop("Efforts", "Esfuerzos"),
                EFFORTS,
                false,
            ));
        card = card.child(heading);
        for model in models {
            let images = matches!(
                value(&model.fields, "vision"),
                Some(SettingValue::Flag(true))
            );
            let efforts = value(&model.fields, "efforts")
                .map(|v| {
                    v.wire()
                        .split([',', ' '])
                        .filter(|e| !e.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                })
                .filter(|e| !e.is_empty())
                .unwrap_or_else(|| "—".into());
            card = card.child(
                row()
                    .w_full()
                    .h(38.)
                    .px(16.)
                    .gap(16.)
                    .items_center()
                    .border_sides([1., 0., 0., 0.], t.line_1)
                    .child(
                        text(model.id.clone())
                            .font(type_::CODE_UI)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        text(tokens(value(&model.fields, "contextWindow")))
                            .font(type_::UI)
                            .color(t.ink_1)
                            .w(CONTEXT)
                            .min_w(CONTEXT)
                            .align(rune::Align::End),
                    )
                    .child(
                        text(tokens(value(&model.fields, "maxOutput")))
                            .font(type_::UI)
                            .color(t.ink_1)
                            .w(REPLY)
                            .min_w(REPLY)
                            .align(rune::Align::End),
                    )
                    .child(row().w(IMAGES).min_w(IMAGES).child(if images {
                        icon(&icons::CHECK, 13.).color(t.ink_1)
                    } else {
                        text("—").font(type_::UI).color(t.ink_3)
                    }))
                    .child(
                        text(efforts)
                            .font(type_::UI)
                            .color(t.ink_2)
                            .w(EFFORTS)
                            .min_w(EFFORTS)
                            .truncate(),
                    ),
            );
        }
    }
    moxen_ui::tokens::Elevation::Raised.apply(
        card.key(format!("harness-server-{}", item.id))
            .radius(radius::LG)
            .clip_rounded(radius::LG)
            .fill(t.surface_raised),
        theme,
    )
}
