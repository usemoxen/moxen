//! The Moxen Harness's model servers:
//! - Overview: one raised card per server with its address, API format,
//!   service tier, requests at once, key location, and an aligned clickable
//!   table of its models.
//! - Add server: server-supplied presets (including Amazon Bedrock OpenAI &
//!   Anthropic with quick AWS region switching), API format, OS Keychain / env
//!   variable / keyless auth, service tier (Flex, Priority, …), live async
//!   model discovery (defaulting to Global CRIS on Bedrock with regional
//!   search & toggle), and manual model ID entry.
//! - Edit server & Edit model: grouped settings, collapsible Template quirks,
//!   working Test/Probe/Duplicate/Export/Remove actions, and a full Models
//!   table with `+ Add model` (discovery or manual) and per-model editing
//!   (context window, longest reply, images, family, efforts chips, service
//!   tier, and resolved quirks).

use std::collections::{HashSet, VecDeque};

use moxen_agent_data::{
    language,
    settings::{
        DiscoverRequest, DiscoveredModel, Discovery, FieldKind, ListFieldSchema, ListFieldValue,
        ListItem, ListSchema, ProviderPreset, SettingKind, SettingValue, SettingView, Snapshot,
        filter_discovered_models, has_cris_profiles, is_cris_regional, model_document,
        profile_document_with_options,
    },
};
use moxen_ui::{
    Theme,
    controls::button,
    field, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{El, ScrollSpec, TextEdit, col, el, icon, row, text, text_input};

use crate::State;

use super::{labels, listeditor, render};

pub const PROFILES: &str = "providers.harness.profiles";

/// The models table's fixed columns, so the tables line up across cards.
const CONTEXT: f32 = 84.;
const REPLY: f32 = 104.;
const IMAGES: f32 = 64.;
const EFFORTS: f32 = 156.;

const AWS_REGIONS: &[&str] = &[
    "us-east-1",
    "us-west-2",
    "eu-north-1",
    "eu-central-1",
    "eu-west-1",
    "ap-northeast-1",
];

const SERVICE_TIERS: &[(&str, &str, &str)] = &[
    ("", "Server default", "Por defecto"),
    ("default", "Standard", "Estándar"),
    ("flex", "Flex", "Flex"),
    ("priority", "Priority", "Priority"),
    ("ultrafast", "Ultrafast", "Ultrafast"),
    ("reserved", "Reserved", "Reserved"),
    ("auto", "Auto", "Auto"),
];

const CONTEXT_PRESETS: &[(&str, u64)] = &[
    ("32K", 32_768),
    ("64K", 65_536),
    ("128K", 131_072),
    ("200K", 200_000),
    ("256K", 262_144),
    ("512K", 524_288),
    ("1M", 1_048_576),
];

const OUTPUT_PRESETS: &[(&str, u64)] = &[
    ("8K", 8_192),
    ("16K", 16_384),
    ("32K", 32_768),
    ("64K", 65_536),
    ("128K", 131_072),
    ("256K", 262_144),
];

const EFFORT_LEVELS: &[&str] = &[
    "none", "off", "minimal", "low", "medium", "high", "xhigh", "max",
];

/// State for the Model servers add/edit/model flow inside Settings.
#[derive(Default)]
pub struct ServersUi {
    pub screen: Option<ServerScreen>,
}

impl ServersUi {
    pub fn is_open(&self) -> bool {
        self.screen.is_some()
    }

    pub fn close(&mut self) {
        self.screen = None;
    }

    pub fn open_add(&mut self, snapshot: Option<&Snapshot>) {
        let mut add = AddServerState::default();
        if let Some(presets) = snapshot.and_then(presets_of)
            && let Some(first) = presets.first()
        {
            add.apply_preset(first, snapshot);
        }
        self.screen = Some(ServerScreen::Add(Box::new(add)));
    }

    pub fn open_add_preset(&mut self, preset_id: &str, snapshot: Option<&Snapshot>) {
        let mut add = AddServerState::default();
        if let Some(presets) = snapshot.and_then(presets_of)
            && let Some(preset) = presets.iter().find(|p| p.id == preset_id)
        {
            add.apply_preset(preset, snapshot);
        }
        self.screen = Some(ServerScreen::Add(Box::new(add)));
    }

    pub fn open_edit(&mut self, id: String, model: Option<String>) {
        self.screen = Some(ServerScreen::Edit(Box::new(EditServerState {
            id,
            model,
            adding_models: false,
            manual_model: TextEdit::default(),
            discovered: Vec::new(),
            selected: HashSet::new(),
            discovery_host: None,
            discovery_error: None,
            model_filter: TextEdit::default(),
            show_all_regions: false,
            quirks_open: false,
        })));
    }

    pub fn on_discovered(&mut self, discovery: Discovery) {
        match &mut self.screen {
            Some(ServerScreen::Add(add)) => {
                add.discovery_host = discovery.host;
                add.discovery_error = discovery.error;
                add.discovered = discovery.models;
                add.selected.clear();
                add.show_all_regions = false;
                add.error = None;
            }
            Some(ServerScreen::Edit(edit)) => {
                edit.discovery_host = discovery.host;
                edit.discovery_error = discovery.error;
                edit.discovered = discovery.models;
                edit.selected.clear();
                edit.show_all_regions = false;
            }
            None => {}
        }
    }
}

pub enum ServerScreen {
    Add(Box<AddServerState>),
    Edit(Box<EditServerState>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthMode {
    #[default]
    Keychain,
    Env,
    None,
}

pub struct AddServerState {
    pub preset_id: Option<String>,
    pub profile_id: TextEdit,
    pub label: TextEdit,
    pub base_url: TextEdit,
    pub api_format: String,
    pub auth_mode: AuthMode,
    pub api_key: TextEdit,
    pub api_key_env: TextEdit,
    pub service_tier: String,
    pub manual_model: TextEdit,
    pub manual_models: Vec<String>,
    pub discovered: Vec<DiscoveredModel>,
    pub selected: HashSet<String>,
    pub discovery_host: Option<String>,
    pub discovery_error: Option<String>,
    pub model_filter: TextEdit,
    pub show_all_regions: bool,
    pub error: Option<String>,
}

impl Default for AddServerState {
    fn default() -> Self {
        Self {
            preset_id: None,
            profile_id: TextEdit::new("server"),
            label: TextEdit::default(),
            base_url: TextEdit::new("http://localhost:8080"),
            api_format: "chat".into(),
            auth_mode: AuthMode::None,
            api_key: TextEdit::new("").secure(),
            api_key_env: TextEdit::default(),
            service_tier: String::new(),
            manual_model: TextEdit::default(),
            manual_models: Vec::new(),
            discovered: Vec::new(),
            selected: HashSet::new(),
            discovery_host: None,
            discovery_error: None,
            model_filter: TextEdit::default(),
            show_all_regions: false,
            error: None,
        }
    }
}

impl AddServerState {
    pub fn apply_preset(&mut self, preset: &ProviderPreset, snapshot: Option<&Snapshot>) {
        self.preset_id = Some(preset.id.clone());
        self.base_url = TextEdit::new(&preset.base_url);
        self.api_format = preset.api_format.clone();
        self.profile_id = TextEdit::new(free_profile_id(&preset.profile_id, snapshot));
        self.label = TextEdit::default();
        self.api_key = TextEdit::new("").secure();
        if let Some(env) = &preset.key_env {
            self.auth_mode = AuthMode::Keychain;
            self.api_key_env = TextEdit::new(env);
        } else {
            self.auth_mode = AuthMode::None;
            self.api_key_env = TextEdit::default();
        }
        if self.api_format == "anthropic" {
            self.service_tier.clear();
        }
        self.discovered.clear();
        self.selected.clear();
        self.discovery_host = None;
        self.discovery_error = None;
        self.model_filter = TextEdit::default();
        self.show_all_regions = false;
        self.error = None;
    }

    fn add_manual_from_input(&mut self) {
        let raw = self.manual_model.text.trim().to_string();
        if raw.is_empty() {
            return;
        }
        for part in raw.split(',') {
            let id = part.trim();
            if !id.is_empty() && !self.manual_models.iter().any(|existing| existing == id) {
                self.manual_models.push(id.to_string());
            }
        }
        self.manual_model = TextEdit::default();
        self.error = None;
    }
}

pub struct EditServerState {
    pub id: String,
    pub model: Option<String>,
    pub adding_models: bool,
    pub manual_model: TextEdit,
    pub discovered: Vec<DiscoveredModel>,
    pub selected: HashSet<String>,
    pub discovery_host: Option<String>,
    pub discovery_error: Option<String>,
    pub model_filter: TextEdit,
    pub show_all_regions: bool,
    pub quirks_open: bool,
}

fn presets_of(snapshot: &Snapshot) -> Option<&[ProviderPreset]> {
    let view = snapshot.find(PROFILES)?;
    match &view.kind {
        SettingKind::List(schema) => Some(&schema.presets),
        _ => None,
    }
}

fn free_profile_id(base: &str, snapshot: Option<&Snapshot>) -> String {
    let taken: HashSet<&str> = snapshot
        .and_then(|s| s.find(PROFILES))
        .map(|view| view.items.iter().map(|item| item.id.as_str()).collect())
        .unwrap_or_default();
    if !taken.contains(base) {
        return base.to_string();
    }
    for n in 2.. {
        let candidate = format!("{base}-{n}");
        if !taken.contains(candidate.as_str()) {
            return candidate;
        }
    }
    unreachable!()
}

fn clean_profile_id(raw: &str, fallback_url: &str) -> String {
    let candidate = raw.trim().to_ascii_lowercase();
    let source = if candidate.is_empty() {
        fallback_url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap_or("server")
    } else {
        candidate.as_str()
    };
    let mut out = String::new();
    for ch in source.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if trimmed.is_empty() {
        "server".into()
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Extracts the AWS region from a `bedrock-runtime.<region>.amazonaws.com` or
/// `bedrock-mantle.<region>.api.aws` URL, if present.
pub fn extract_bedrock_region(url: &str) -> Option<String> {
    let after_scheme = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let host = after_scheme.split('/').next()?;
    let rest = host
        .strip_prefix("bedrock-runtime.")
        .or_else(|| host.strip_prefix("bedrock-mantle."))?;
    let region = rest.split('.').next()?;
    if region.is_empty() {
        None
    } else {
        Some(region.to_ascii_lowercase())
    }
}

/// Rewrites the AWS region segment inside a Bedrock endpoint URL.
pub fn replace_bedrock_region(url: &str, region: &str) -> String {
    for prefix in ["https://bedrock-runtime.", "https://bedrock-mantle."] {
        if let Some(rest) = url.trim().strip_prefix(prefix)
            && let Some((_, tail)) = rest.split_once('.')
        {
            return format!("{prefix}{region}.{tail}");
        }
    }
    url.to_string()
}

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

fn tier_label(raw: &str) -> &'static str {
    let spanish = language::spanish();
    SERVICE_TIERS
        .iter()
        .find(|(v, _, _)| *v == raw)
        .map(|(_, en, es)| if spanish { *es } else { *en })
        .unwrap_or("Standard")
}

fn model_caps_summary(model: &DiscoveredModel) -> String {
    let mut parts = Vec::new();
    if let Some(ctx) = model.context_window {
        parts.push(labels::number(ctx as f64, true));
    }
    if let Some(out) = model.max_output {
        parts.push(format!("{} out", labels::number(out as f64, true)));
    }
    if model.vision == Some(true) {
        parts.push(language::desktop("images", "imágenes").into());
    }
    if !model.efforts.is_empty() {
        let range = if model.efforts.len() == 1 {
            model.efforts[0].clone()
        } else {
            format!(
                "{}–{}",
                model.efforts[0],
                model.efforts[model.efforts.len() - 1]
            )
        };
        parts.push(range);
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------------------
// Overview (rendered on the Moxen Harness settings page)
// ---------------------------------------------------------------------------

pub fn view(s: &State, theme: Theme, snapshot: &Snapshot) -> Option<El> {
    let t = theme.palette();
    let view: &SettingView = snapshot.find(PROFILES)?;
    let formats: Vec<(String, String)> = match &view.kind {
        SettingKind::List(schema) => schema
            .fields
            .iter()
            .find(|f| f.path == "apiFormat")
            .map(|f| match &f.kind {
                FieldKind::Enum(choices) => choices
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
        let snap = s
            .settings
            .snapshot(s.source.server())
            .and_then(|arc| (*arc).as_ref().ok().cloned());
        s.settings.servers.open_add(snap.as_ref());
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
            vec![row().px(16.).py(14.).child(
                text(language::tr(language::desktop(
                    "No model servers yet: add Amazon Bedrock, Ollama, llama.cpp, vLLM, or a hosted API.",
                    "Aún no hay servidores: añade Amazon Bedrock, Ollama, llama.cpp, vLLM o una API alojada.",
                )))
                .font(type_::SMALL)
                .color(t.ink_3),
            )],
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
    if let Some(tier) = value(&item.fields, "serviceTier") {
        let raw = tier.wire();
        if !raw.is_empty() {
            title = title.child(pill(tier_label(&raw), t.accent_soft, t.accent_ink));
        }
    }
    let mut facts = row().items_center().gap(16.).flex_wrap();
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
    let key = value(&item.fields, "apiKey");
    let env = value(&item.fields, "apiKeyEnv");
    let key_words = match (&key, &env) {
        (Some(_), _) => language::desktop("Key in Keychain", "Clave en el Llavero").to_string(),
        (None, Some(var)) => format!(
            "{} ${}",
            language::desktop("Key from", "Clave de"),
            var.wire()
        ),
        (None, None) => language::desktop("No key", "Sin clave").to_string(),
    };
    facts = facts.child(
        row()
            .items_center()
            .gap(5.)
            .child(icon(&icons::LOCK, 11.).color(t.ink_3))
            .child(text(key_words).font(type_::SMALL).color(t.ink_3)),
    );
    let id = item.id.clone();
    let edit = button(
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
        s.settings.servers.open_edit(id.clone(), None);
    })
    .child(
        text(language::desktop("Edit", "Editar"))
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
        card = card.child(models_table_header(t, false));
        for model in models {
            card = card.child(model_table_row(&item.id, model, t, false));
        }
    }
    Elevation::Raised.apply(
        card.key(format!("harness-server-{}", item.id))
            .radius(radius::LG)
            .clip_rounded(radius::LG)
            .fill(t.surface_raised),
        theme,
    )
}

fn models_table_header(t: moxen_ui::Palette, show_chevron: bool) -> El {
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
    let mut header = row()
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
    if show_chevron {
        header = header.child(el().w(11.).min_w(11.));
    }
    header
}

fn model_table_row(
    server_id: &str,
    model: &ListItem,
    t: moxen_ui::Palette,
    show_chevron: bool,
) -> El {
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
    let own_tier = field(&model.fields, "serviceTier")
        .filter(|f| f.explicit)
        .map(|f| f.value.wire())
        .filter(|s| !s.is_empty());
    let custom_label = value(&model.fields, "label")
        .map(|v| v.wire())
        .filter(|s| !s.is_empty() && s != &model.id);
    let sid = server_id.to_string();
    let mid = model.id.clone();
    let mut name_col = row().grow(1.).min_w(0.).items_center().gap(8.);
    if let Some(label) = &custom_label {
        name_col = name_col
            .child(
                text(label.clone())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .truncate(),
            )
            .child(
                text(model.id.clone())
                    .font(type_::CODE_UI)
                    .color(t.ink_3)
                    .truncate(),
            );
    } else {
        name_col = name_col.child(
            text(model.id.clone())
                .font(type_::CODE_UI)
                .color(t.ink_1)
                .truncate(),
        );
    }
    if let Some(tier) = own_tier {
        name_col = name_col.child(pill(tier_label(&tier), t.accent_soft, t.accent_ink));
    }
    let mut content = row()
        .w_full()
        .h(38.)
        .px(16.)
        .gap(16.)
        .items_center()
        .border_sides([1., 0., 0., 0.], t.line_1)
        .child(name_col)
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
        );
    if show_chevron {
        content = content.child(icon(&icons::RIGHT, 11.).color(t.ink_3));
    }
    button(
        content,
        &format!(
            "harness-model-{}-{}",
            server_id,
            model.id.replace(['/', '.', ':'], "-")
        ),
        &format!("Edit {}", model.id),
        t,
    )
    .on_press(move |s: &mut State| {
        s.settings.servers.open_edit(sid.clone(), Some(mid.clone()));
    })
}

fn pill(label: &str, fill: rune::Color, ink: rune::Color) -> El {
    row()
        .h(18.)
        .px(6.)
        .items_center()
        .radius(radius::XS)
        .fill(fill)
        .child(text(label).font(type_::SMALL).color(ink))
}

// ---------------------------------------------------------------------------
// Detail views (Add server / Edit server / Edit model)
// ---------------------------------------------------------------------------

pub fn detail_view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let Some(view) = snapshot.find(PROFILES) else {
        return col();
    };
    let SettingKind::List(schema) = &view.kind else {
        return col();
    };
    match &s.settings.servers.screen {
        Some(ServerScreen::Add(add)) => add_server_view(s, theme, view, schema, add),
        Some(ServerScreen::Edit(edit)) => {
            edit_server_view(s, theme, snapshot, view, schema, edit, width, popups)
        }
        None => col(),
    }
}

fn back_link(key: &str, label: &str, theme: Theme, on_press: impl Fn(&mut State) + 'static) -> El {
    let t = theme.palette();
    button(row().h(24.).items_center().gap(4.), key, label, t)
        .on_press(on_press)
        .child(icon(&icons::LEFT, 12.).color(t.accent_ink))
        .child(text(label).font(type_::UI_MEDIUM).color(t.accent_ink))
}

fn page_title(label: &str) -> El {
    text(label).font(
        rune::tok::TextStyle::new(18., 600.)
            .lh(24.)
            .tracking(-0.011 * 18.),
    )
}

// ---------------------------------------------------------------------------
// Add server wizard
// ---------------------------------------------------------------------------

fn add_server_view(
    s: &State,
    theme: Theme,
    _view: &SettingView,
    schema: &ListSchema,
    add: &AddServerState,
) -> El {
    let t = theme.palette();
    let spanish = language::spanish();
    let mut out = col().key("server-add-page").w_full().gap(16.);
    out = out.child(back_link(
        "server-add-back",
        language::desktop("Model servers", "Servidores de modelos"),
        theme,
        |s: &mut State| s.settings.servers.close(),
    ));
    out = out.child(
        col()
            .gap(4.)
            .child(
                page_title(language::desktop(
                    "Add a model server",
                    "Añadir un servidor de modelos",
                ))
                .color(t.ink_1),
            )
            .child(
                text(language::desktop(
                    "Pick a preset or enter any OpenAI Responses, Chat Completions, or Anthropic Messages endpoint.",
                    "Elige un ajuste predefinido o escribe cualquier dirección OpenAI Responses, Chat Completions o Anthropic Messages.",
                ))
                .font(type_::UI)
                .color(t.ink_3),
            ),
    );

    // 1. Preset grid (server-supplied PROVIDER_PRESETS)
    if !schema.presets.is_empty() {
        let mut grid_rows: Vec<El> = Vec::new();
        for chunk in schema.presets.chunks(3) {
            let mut r = row().w_full().gap(6.);
            for preset in chunk {
                let chosen = add.preset_id.as_deref() == Some(preset.id.as_str());
                let preset_owned = preset.clone();
                let mut tile = button(
                    col().w_full().px(11.).py(7.).gap(1.).radius(radius::MD),
                    &format!("server-preset-{}", preset.id),
                    &preset.label,
                    t,
                )
                .grow(1.)
                .min_w(0.)
                .fill(if chosen {
                    t.accent_soft
                } else {
                    t.surface_raised
                })
                .border_sides([1., 1., 1., 1.], if chosen { t.accent } else { t.line_1 })
                .checked(chosen)
                .on_press(move |s: &mut State| {
                    let snap = s
                        .settings
                        .snapshot(s.source.server())
                        .and_then(|arc| (*arc).as_ref().ok().cloned());
                    if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                        add.apply_preset(&preset_owned, snap.as_ref());
                    }
                })
                .child(
                    text(language::tr(&preset.label))
                        .font(type_::UI_MEDIUM)
                        .color(if chosen { t.accent_ink } else { t.ink_1 })
                        .truncate(),
                )
                .child(
                    text(language::tr(&preset.hint))
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .truncate(),
                );
                if chosen {
                    tile = tile.border_sides([1.5, 1.5, 1.5, 1.5], t.accent);
                }
                r = r.child(tile);
            }
            for _ in chunk.len()..3 {
                r = r.child(el().grow(1.).min_w(0.));
            }
            grid_rows.push(r);
        }
        out = out.child(
            col()
                .w_full()
                .gap(6.)
                .child(
                    text(language::desktop("Presets", "Preajustes"))
                        .font(type_::SECTION)
                        .color(t.ink_1),
                )
                .children(grid_rows),
        );
    }

    // 2. Connection group
    let mut conn_rows: Vec<El> = Vec::new();
    // Bedrock quick AWS region strip when URL targets bedrock-runtime / bedrock-mantle
    if let Some(current_region) = extract_bedrock_region(&add.base_url.text) {
        let mut regions = row().gap(6.).flex_wrap();
        for region in AWS_REGIONS {
            let active = current_region == *region;
            let reg = region.to_string();
            regions = regions.child(
                button(
                    row().h(24.).px(9.).items_center().radius(radius::SM),
                    &format!("server-add-region-{region}"),
                    region,
                    t,
                )
                .fill(if active {
                    t.accent_soft
                } else {
                    t.surface_sunk
                })
                .border_sides([1., 1., 1., 1.], if active { t.accent } else { t.line_1 })
                .checked(active)
                .on_press(move |s: &mut State| {
                    if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                        let next = replace_bedrock_region(&add.base_url.text, &reg);
                        add.base_url = TextEdit::new(next);
                        add.discovered.clear();
                        add.selected.clear();
                        add.discovery_error = None;
                    }
                })
                .child(text(*region).font(type_::CODE_UI).color(if active {
                    t.accent_ink
                } else {
                    t.ink_2
                })),
            );
        }
        conn_rows.push(field::set_row(
            "server-add-region-row",
            language::desktop("AWS region", "Región de AWS"),
            Some(language::desktop(
                "Source region for the bedrock-runtime endpoint. Global CRIS routes across commercial regions automatically.",
                "Región origen para el endpoint bedrock-runtime. Global CRIS enruta automáticamente entre regiones comerciales.",
            )),
            regions,
            true,
            false,
            t,
        ));
    }

    // Base URL
    conn_rows.push(field::set_row(
        "server-add-url-row",
        language::desktop("Base URL", "URL base"),
        Some(language::desktop(
            "Server address, with or without /v1. For endpoints under a subpath (such as /openai/v1 or /anthropic), include that path.",
            "Dirección del servidor, con o sin /v1. Para rutas como /openai/v1 o /anthropic, incluye esa ruta.",
        )),
        text_input(&add.base_url, type_::CODE_UI)
            .key("server-add-url")
            .w_full()
            .h(30.)
            .px(8.)
            .py(5.)
            .single_line()
            .label("Base URL")
            .placeholder("https://bedrock-runtime.us-east-1.amazonaws.com/openai/v1", t.ink_3)
            .caret(t.ink_1, t.accent_soft)
            .fill(t.surface_sunk)
            .radius(radius::SM)
            .border_sides([1., 1., 1., 1.], t.line_2)
            .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                Some(ServerScreen::Add(add)) => &mut add.base_url,
                _ => unreachable!("add screen active"),
            }),
        true,
        false,
        t,
    ));

    // API Format segmented control
    let format_options = vec![
        ("chat".to_string(), "Chat Completions".to_string()),
        ("responses".to_string(), "OpenAI Responses".to_string()),
        ("anthropic".to_string(), "Anthropic Messages".to_string()),
    ];
    conn_rows.push(field::set_row(
        "server-add-format-row",
        language::desktop("API format", "Formato de API"),
        None,
        field::segmented(
            "server-add-format",
            "API format",
            &format_options,
            &add.api_format,
            t,
            |s: &mut State, val| {
                if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                    add.api_format = val.to_string();
                    if val == "anthropic" {
                        add.service_tier.clear();
                    }
                }
            },
        ),
        false,
        false,
        t,
    ));

    // Auth mode + credential input
    let auth_options = vec![
        (
            "keychain".to_string(),
            language::desktop("OS Keychain", "Llavero").to_string(),
        ),
        (
            "env".to_string(),
            language::desktop("Env variable", "Variable env").to_string(),
        ),
        (
            "none".to_string(),
            language::desktop("None", "Ninguna").to_string(),
        ),
    ];
    let auth_current = match add.auth_mode {
        AuthMode::Keychain => "keychain",
        AuthMode::Env => "env",
        AuthMode::None => "none",
    };
    let mut auth_control = col().w_full().gap(8.).child(field::segmented(
        "server-add-auth",
        "Authentication",
        &auth_options,
        auth_current,
        t,
        |s: &mut State, val| {
            if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                add.auth_mode = match val {
                    "keychain" => AuthMode::Keychain,
                    "env" => AuthMode::Env,
                    _ => AuthMode::None,
                };
            }
        },
    ));
    match add.auth_mode {
        AuthMode::Keychain => {
            auth_control = auth_control.child(
                text_input(&add.api_key, type_::CODE_UI)
                    .key("server-add-api-key")
                    .w_full()
                    .h(30.)
                    .px(8.)
                    .py(5.)
                    .single_line()
                    .label("API key")
                    .placeholder(
                        language::desktop(
                            "Paste API key (stored only in OS Keychain, never in config.json)",
                            "Pega la clave de API (guardada solo en el Llavero, nunca en config.json)",
                        ),
                        t.ink_3,
                    )
                    .caret(t.ink_1, t.accent_soft)
                    .fill(t.surface_sunk)
                    .radius(radius::SM)
                    .border_sides([1., 1., 1., 1.], t.line_2)
                    .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                        Some(ServerScreen::Add(add)) => &mut add.api_key,
                        _ => unreachable!("add screen active"),
                    }),
            );
        }
        AuthMode::Env => {
            auth_control = auth_control.child(
                text_input(&add.api_key_env, type_::CODE_UI)
                    .key("server-add-key-env")
                    .w(280.)
                    .h(30.)
                    .px(8.)
                    .py(5.)
                    .single_line()
                    .label("API key variable")
                    .placeholder("AWS_BEARER_TOKEN_BEDROCK", t.ink_3)
                    .caret(t.ink_1, t.accent_soft)
                    .fill(t.surface_sunk)
                    .radius(radius::SM)
                    .border_sides([1., 1., 1., 1.], t.line_2)
                    .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                        Some(ServerScreen::Add(add)) => &mut add.api_key_env,
                        _ => unreachable!("add screen active"),
                    }),
            );
        }
        AuthMode::None => {
            auth_control = auth_control.child(
                text(language::desktop(
                    "No Authorization header will be sent (typical for local Ollama, LM Studio, or llama.cpp).",
                    "No se enviará cabecera de autorización (habitual para Ollama, LM Studio o llama.cpp en local).",
                ))
                .font(type_::SMALL)
                .color(t.ink_3),
            );
        }
    }
    conn_rows.push(field::set_row(
        "server-add-auth-row",
        language::desktop("Authentication", "Autenticación"),
        None,
        auth_control,
        true,
        false,
        t,
    ));

    // Service tier (OpenAI Responses / Chat Completions)
    if add.api_format != "anthropic" {
        let mut tiers = row().gap(6.).flex_wrap();
        for (val, en, es) in SERVICE_TIERS {
            let active = add.service_tier == *val;
            let value_owned = (*val).to_string();
            let lbl = if spanish { *es } else { *en };
            tiers = tiers.child(
                button(
                    row().h(24.).px(9.).items_center().radius(radius::SM),
                    &format!(
                        "server-add-tier-{}",
                        if val.is_empty() { "unset" } else { val }
                    ),
                    lbl,
                    t,
                )
                .fill(if active {
                    t.accent_soft
                } else {
                    t.surface_sunk
                })
                .border_sides([1., 1., 1., 1.], if active { t.accent } else { t.line_1 })
                .checked(active)
                .on_press(move |s: &mut State| {
                    if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                        add.service_tier = value_owned.clone();
                    }
                })
                .child(text(lbl).font(type_::SMALL).color(if active {
                    t.accent_ink
                } else {
                    t.ink_2
                })),
            );
        }
        conn_rows.push(field::set_row(
            "server-add-tier-row",
            language::desktop("Service tier", "Nivel de servicio"),
            Some(language::desktop(
                "Sent as service_tier on requests (e.g. Flex for discounted Amazon Bedrock capacity). Overridable per model.",
                "Se envía como service_tier en las peticiones (p. ej. Flex en Amazon Bedrock). Puede cambiarse por modelo.",
            )),
            tiers,
            true,
            false,
            t,
        ));
    }

    // Profile ID & optional display name
    conn_rows.push(field::set_row(
        "server-add-identity-row",
        language::desktop("Profile ID & name", "ID y nombre del perfil"),
        Some(language::desktop(
            "The ID names the provider instance (harness/<id>). Display name is optional.",
            "El ID da nombre a la instancia (harness/<id>). El nombre visible es opcional.",
        )),
        row()
            .w_full()
            .gap(10.)
            .child(
                text_input(&add.profile_id, type_::CODE_UI)
                    .key("server-add-id")
                    .grow(1.)
                    .min_w(0.)
                    .h(30.)
                    .px(8.)
                    .py(5.)
                    .single_line()
                    .label("Profile ID")
                    .placeholder("bedrock", t.ink_3)
                    .caret(t.ink_1, t.accent_soft)
                    .fill(t.surface_sunk)
                    .radius(radius::SM)
                    .border_sides([1., 1., 1., 1.], t.line_2)
                    .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                        Some(ServerScreen::Add(add)) => &mut add.profile_id,
                        _ => unreachable!("add screen active"),
                    }),
            )
            .child(
                text_input(&add.label, type_::UI)
                    .key("server-add-label")
                    .grow(1.)
                    .min_w(0.)
                    .h(30.)
                    .px(8.)
                    .py(5.)
                    .single_line()
                    .label("Display name")
                    .placeholder(
                        language::desktop("Display name (optional)", "Nombre visible (opcional)"),
                        t.ink_3,
                    )
                    .caret(t.ink_1, t.accent_soft)
                    .fill(t.surface_sunk)
                    .radius(radius::SM)
                    .border_sides([1., 1., 1., 1.], t.line_2)
                    .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                        Some(ServerScreen::Add(add)) => &mut add.label,
                        _ => unreachable!("add screen active"),
                    }),
            ),
        true,
        false,
        t,
    ));

    out = out.child(field::group(
        "server-add-connection",
        Some(language::desktop("Connection", "Conexión")),
        None,
        conn_rows,
        theme,
    ));

    // 3. Models group: Discover + Manual input + Global CRIS filter + Checklist
    let discovering = s.source.server().discovering_models();
    let mut models_body = col().w_full().gap(10.).px(16.).py(14.);
    let discover_label = if discovering {
        language::desktop("Discovering…", "Descubriendo…")
    } else {
        language::desktop("Discover models", "Descubrir modelos")
    };
    let discover_btn = field::secondary_button("server-add-discover", discover_label, theme)
        .disabled(discovering)
        .on_press(|s: &mut State| {
            let req = match &s.settings.servers.screen {
                Some(ServerScreen::Add(add)) => DiscoverRequest {
                    base_url: add.base_url.text.trim().to_string(),
                    api_format: add.api_format.clone(),
                    api_key_env: (add.auth_mode == AuthMode::Env)
                        .then(|| add.api_key_env.text.trim().to_string())
                        .filter(|v| !v.is_empty()),
                    api_key: (add.auth_mode == AuthMode::Keychain)
                        .then(|| add.api_key.text.trim().to_string())
                        .filter(|v| !v.is_empty()),
                    profile_id: None,
                },
                _ => return,
            };
            if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                add.discovery_error = None;
            }
            s.source.server_mut().discover_models(req);
            if let Some(discovery) = s.source.server_mut().take_discovered() {
                s.settings.servers.on_discovered(discovery);
            }
        });
    let manual_row = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(discover_btn)
        .child(
            text_input(&add.manual_model, type_::CODE_UI)
                .key("server-add-manual-model")
                .grow(1.)
                .min_w(0.)
                .h(30.)
                .px(8.)
                .py(5.)
                .single_line()
                .label("Add model ID")
                .placeholder(
                    language::desktop(
                        "Or type a model ID (e.g. global.moonshotai.kimi-k3.1)",
                        "O escribe un ID de modelo (p. ej. global.moonshotai.kimi-k3.1)",
                    ),
                    t.ink_3,
                )
                .caret(t.ink_1, t.accent_soft)
                .fill(t.surface_sunk)
                .radius(radius::SM)
                .border_sides([1., 1., 1., 1.], t.line_2)
                .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                    Some(ServerScreen::Add(add)) => &mut add.manual_model,
                    _ => unreachable!("add screen active"),
                })
                .on_key(|s: &mut State, ev: &rune::KeyEvent, _| {
                    if ev.key == rune::Key::Enter
                        && let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut()
                    {
                        add.add_manual_from_input();
                        return true;
                    }
                    false
                }),
        )
        .child(
            field::secondary_button(
                "server-add-manual-btn",
                language::desktop("Add ID", "Añadir ID"),
                theme,
            )
            .on_press(|s: &mut State| {
                if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                    add.add_manual_from_input();
                }
            }),
        );
    models_body = models_body.child(manual_row);

    if let Some(err) = &add.discovery_error {
        models_body = models_body.child(field::inline_notice(
            "server-add-discover-error",
            err,
            true,
            t,
        ));
    }

    if !add.manual_models.is_empty() {
        let mut chips = row().w_full().gap(6.).flex_wrap();
        for id in &add.manual_models {
            let remove_id = id.clone();
            chips = chips.child(field::chip(
                &format!(
                    "server-add-manual-chip-{}",
                    id.replace(['/', '.', ':'], "-")
                ),
                id,
                t,
                move |s: &mut State| {
                    if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                        add.manual_models.retain(|m| m != &remove_id);
                    }
                },
            ));
        }
        models_body = models_body.child(chips);
    }

    if !add.discovered.is_empty() {
        models_body = models_body.child(discovered_models_picker(
            "server-add",
            &add.discovered,
            &add.selected,
            &add.model_filter,
            add.show_all_regions,
            add.discovery_host.as_deref(),
            t,
            |s| match &mut s.settings.servers.screen {
                Some(ServerScreen::Add(add)) => &mut add.model_filter,
                _ => unreachable!("add screen active"),
            },
            |s, all| {
                if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                    add.show_all_regions = all;
                }
            },
            |s, id| {
                if let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
                    if !add.selected.remove(&id) {
                        add.selected.insert(id);
                    }
                    add.error = None;
                }
            },
        ));
    }

    let total_picked = add.selected.len()
        + add
            .manual_models
            .iter()
            .filter(|id| !add.selected.contains(id.as_str()))
            .count();
    let count_line = if total_picked == 0 {
        language::desktop(
            "Discover models or add at least one model ID to continue.",
            "Descubre modelos o añade al menos un ID de modelo para continuar.",
        )
        .to_string()
    } else if spanish {
        format!(
            "{total_picked} {} {}",
            if total_picked == 1 {
                "modelo seleccionado"
            } else {
                "modelos seleccionados"
            },
            ""
        )
        .trim()
        .to_string()
    } else {
        format!(
            "{total_picked} {} selected",
            if total_picked == 1 { "model" } else { "models" }
        )
    };
    models_body = models_body.child(text(count_line).font(type_::SMALL).color(t.ink_3));

    out = out.child(field::group(
        "server-add-models",
        Some(language::desktop("Models", "Modelos")),
        None,
        vec![models_body],
        theme,
    ));

    if let Some(err) = &add.error {
        out = out.child(field::inline_notice("server-add-error", err, true, t));
    }

    // 4. Footer actions
    let footer = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            field::primary_button(
                "server-add-save",
                language::desktop("Add server", "Añadir servidor"),
                t,
            )
            .on_press(|s: &mut State| save_new_server(s)),
        )
        .child(
            field::secondary_button(
                "server-add-cancel",
                language::desktop("Cancel", "Cancelar"),
                theme,
            )
            .on_press(|s: &mut State| s.settings.servers.close()),
        );
    out.child(footer)
}

fn save_new_server(s: &mut State) {
    let (id, document, secret_key) = {
        let Some(ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() else {
            return;
        };
        // Include anything currently typed in the manual model input even if the user didn't click Add ID first.
        add.add_manual_from_input();
        let mut models: Vec<DiscoveredModel> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for model in &add.discovered {
            if add.selected.contains(&model.id) && seen.insert(model.id.clone()) {
                models.push(model.clone());
            }
        }
        for manual in &add.manual_models {
            if seen.insert(manual.clone()) {
                models.push(DiscoveredModel::bare(manual.clone()));
            }
        }
        let key_env = if add.auth_mode == AuthMode::Env {
            add.api_key_env.text.trim()
        } else {
            ""
        };
        let tier = if add.api_format == "anthropic" || add.service_tier.trim().is_empty() {
            None
        } else {
            Some(add.service_tier.as_str())
        };
        let label = add.label.text.trim();
        let label_opt = (!label.is_empty()).then_some(label);
        let document = match profile_document_with_options(
            &add.base_url.text,
            &add.api_format,
            key_env,
            label_opt,
            tier,
            &models,
        ) {
            Ok(doc) => doc,
            Err(error) => {
                add.error = Some(error);
                return;
            }
        };
        let id = clean_profile_id(&add.profile_id.text, &add.base_url.text);
        let secret = (add.auth_mode == AuthMode::Keychain)
            .then(|| add.api_key.text.trim().to_string())
            .filter(|v| !v.is_empty());
        (id, document, secret)
    };
    let mut writes = vec![(format!("{PROFILES}[{id}]"), document)];
    if let Some(secret) = secret_key {
        writes.push((format!("{PROFILES}[{id}].apiKey"), secret));
    }
    s.settings.queue_writes(s.source.server_mut(), writes);
    s.settings.servers.close();
    s.settings.collect(s.source.server_mut());
}

#[allow(clippy::too_many_arguments)]
fn discovered_models_picker(
    prefix: &str,
    models: &[DiscoveredModel],
    selected: &HashSet<String>,
    filter: &TextEdit,
    show_all_regions: bool,
    host: Option<&str>,
    t: moxen_ui::Palette,
    on_edit_filter: impl Fn(&mut State) -> &mut TextEdit + 'static,
    on_toggle_regions: impl Fn(&mut State, bool) + Clone + 'static,
    on_toggle_model: impl Fn(&mut State, String) + Clone + 'static,
) -> El {
    let cris = has_cris_profiles(models);
    let shown = filter_discovered_models(models, &filter.text, show_all_regions);
    let global_count = models.iter().filter(|m| !is_cris_regional(&m.id)).count();
    let placeholder = if cris {
        language::desktop(
            "Filter models, or type us., eu., ap. for regional CRIS…",
            "Filtra modelos o escribe us., eu., ap. para CRIS regional…",
        )
    } else {
        language::desktop("Filter discovered models…", "Filtrar modelos descubiertos…")
    };
    let mut controls = row().w_full().items_center().gap(8.).child(
        field::search_field(
            &format!("{prefix}-model-filter"),
            "Filter models",
            filter,
            placeholder,
            t,
            on_edit_filter,
        )
        .grow(1.)
        .min_w(0.),
    );
    if cris {
        let options = vec![
            (
                "global".to_string(),
                format!("Global CRIS ({global_count})"),
            ),
            (
                "all".to_string(),
                format!(
                    "{} ({})",
                    language::desktop("All regions", "Todas"),
                    models.len()
                ),
            ),
        ];
        let current = if show_all_regions || !filter.text.trim().is_empty() {
            "all"
        } else {
            "global"
        };
        controls = controls.child(field::segmented(
            &format!("{prefix}-cris-scope"),
            "CRIS scope",
            &options,
            current,
            t,
            move |s: &mut State, val| on_toggle_regions(s, val == "all"),
        ));
    }
    let mut list = col().w_full().gap(2.);
    if shown.is_empty() {
        list = list.child(
            row().px(10.).py(10.).child(
                text(language::desktop(
                    "No discovered models match that filter.",
                    "Ningún modelo descubierto coincide con ese filtro.",
                ))
                .font(type_::SMALL)
                .color(t.ink_3),
            ),
        );
    }
    for model in shown {
        let chosen = selected.contains(&model.id);
        let id_owned = model.id.clone();
        let caps = model_caps_summary(model);
        let toggle = on_toggle_model.clone();
        list = list.child(
            button(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .px(10.)
                    .py(6.)
                    .radius(radius::SM),
                &format!("{prefix}-pick-{}", model.id.replace(['/', '.', ':'], "-")),
                &model.id,
                t,
            )
            .fill(if chosen {
                t.accent_soft
            } else {
                rune::Color::TRANSPARENT
            })
            .checked(chosen)
            .on_press(move |s: &mut State| toggle(s, id_owned.clone()))
            .child(
                el().size(14., 14.)
                    .center()
                    .radius(3.)
                    .fill(if chosen { t.accent } else { t.surface_sunk })
                    .border_sides([1., 1., 1., 1.], if chosen { t.accent } else { t.line_2 })
                    .children(chosen.then(|| icon(&icons::CHECK, 10.).color(t.ink_inverse))),
            )
            .child(
                text(model.id.clone())
                    .font(type_::CODE_UI)
                    .color(t.ink_1)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            )
            .children((!caps.is_empty()).then(|| text(caps).font(type_::SMALL).color(t.ink_3))),
        );
    }
    let mut box_el = col().w_full().gap(8.);
    if let Some(h) = host {
        box_el = box_el.child(
            text(format!(
                "{} {h}",
                language::desktop("Discovered from", "Descubiertos desde")
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    }
    box_el.child(controls).child(
        col()
            .w_full()
            .max_h(260.)
            .radius(radius::SM)
            .fill(t.surface_sunk)
            .border_sides([1., 1., 1., 1.], t.line_1)
            .padding(4.)
            .scroll(ScrollSpec::default())
            .child(list),
    )
}

// ---------------------------------------------------------------------------
// Edit server & Edit model
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn edit_server_view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    schema: &ListSchema,
    edit: &EditServerState,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let t = theme.palette();
    let Some(item) = view.items.iter().find(|entry| entry.id == edit.id) else {
        return col()
            .gap(10.)
            .child(back_link(
                "server-edit-missing-back",
                language::desktop("Model servers", "Servidores de modelos"),
                theme,
                |s: &mut State| s.settings.servers.close(),
            ))
            .child(
                text(language::desktop(
                    "This model server was removed.",
                    "Este servidor de modelos se ha eliminado.",
                ))
                .font(type_::UI)
                .color(t.ink_3),
            );
    };

    if let Some(model_id) = edit.model.as_deref() {
        return edit_model_view(
            s, theme, snapshot, view, schema, item, model_id, width, popups,
        );
    }

    let label = value(&item.fields, "label").map_or(item.title.clone(), |v| v.wire());
    let mut out = col().key("server-edit-page").w_full().gap(16.);
    out = out.child(back_link(
        "server-edit-back",
        language::desktop("Model servers", "Servidores de modelos"),
        theme,
        |s: &mut State| s.settings.servers.close(),
    ));

    // Title + actions row
    let id = item.id.clone();
    let mut actions = row().items_center().gap(6.);
    {
        let id = id.clone();
        actions = actions.child(
            field::secondary_button(
                "server-edit-test",
                language::desktop("Test", "Probar"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().test_harness(&id, None);
            }),
        );
    }
    {
        let id = id.clone();
        actions = actions.child(
            field::secondary_button(
                "server-edit-probe",
                language::desktop("Probe", "Sondear"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().probe_harness(&id, None);
            }),
        );
    }
    {
        let id = id.clone();
        let copy_id = free_profile_id(&format!("{id}-copy"), Some(snapshot));
        actions = actions.child(
            field::secondary_button(
                "server-edit-duplicate",
                language::desktop("Duplicate", "Duplicar"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source
                    .server_mut()
                    .duplicate_setting(PROFILES, &id, &copy_id);
                s.settings.collect(s.source.server_mut());
            }),
        );
    }
    {
        let id = id.clone();
        actions = actions.child(
            field::secondary_button(
                "server-edit-export",
                language::desktop("Export", "Exportar"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().export_profile(&id);
                s.settings.collect(s.source.server_mut());
            }),
        );
    }
    {
        let id = id.clone();
        actions = actions.child(
            field::danger_button(
                "server-edit-remove",
                language::desktop("Remove", "Quitar"),
                t,
            )
            .on_press(move |s: &mut State| {
                s.settings
                    .set(s.source.server_mut(), &format!("{PROFILES}[{id}]"), "");
                s.settings.servers.close();
            }),
        );
    }

    let mut heading_left = row()
        .items_center()
        .gap(8.)
        .child(page_title(&label).color(t.ink_1));
    if label != item.id {
        heading_left = heading_left.child(pill(&item.id, t.surface_sunk, t.ink_3));
    }
    out = out.child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .flex_wrap()
            .child(heading_left)
            .child(el().grow(1.))
            .child(actions),
    );

    if let Some(status) = &item.status {
        out = out.child(field::inline_notice("server-edit-status", status, true, t));
    }
    if let Some(run) = s.source.server().harness_run()
        && let Some(line) = listeditor::harness_run_line(Some(&run), t)
    {
        out = out.child(line);
    }

    // 1. Models card (with + Add model discovery/manual + clickable rows)
    out = out.child(server_models_section(s, theme, item, edit));

    // 2. Grouped profile fields (Endpoint, Sampling, Compaction, Behaviour, Prompt; Template quirks collapsed)
    let mut group_order: Vec<String> = Vec::new();
    for f in &schema.fields {
        if f.hidden || f.path == "models" || !item.shows(f) {
            continue;
        }
        if !group_order.contains(&f.group) {
            group_order.push(f.group.clone());
        }
    }
    for group_name in group_order {
        let fields_in_group: Vec<&ListFieldSchema> = schema
            .fields
            .iter()
            .filter(|f| !f.hidden && f.path != "models" && f.group == group_name && item.shows(f))
            .collect();
        if fields_in_group.is_empty() {
            continue;
        }
        let is_quirks = group_name == "Template quirks";
        if is_quirks && !edit.quirks_open {
            let toggle = button(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .px(16.)
                    .py(12.)
                    .radius(radius::LG),
                "server-edit-quirks-toggle",
                "Template quirks",
                t,
            )
            .on_press(|s: &mut State| {
                if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                    edit.quirks_open = !edit.quirks_open;
                }
            })
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(2.)
                    .child(
                        text(language::tr("Template quirks"))
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1),
                    )
                    .child(
                        text(language::desktop(
                            "Advanced prompt and tool-call overrides — most servers need none of these.",
                            "Ajustes avanzados de plantilla y llamadas a herramientas — la mayoría de servidores no los necesitan.",
                        ))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                    ),
            )
            .child(icon(&icons::DOWN, 12.).color(t.ink_3));
            out = out.child(
                Elevation::Raised.apply(
                    col()
                        .w_full()
                        .radius(radius::LG)
                        .fill(t.surface_raised)
                        .child(toggle),
                    theme,
                ),
            );
            continue;
        }
        let group_desc = fields_in_group
            .iter()
            .find_map(|f| f.group_description.as_deref());
        let mut rows: Vec<El> = Vec::new();
        for f_schema in &fields_in_group {
            let Some(f_val) = item.fields.iter().find(|fv| fv.path == f_schema.path) else {
                continue;
            };
            let entry = render::entry_view(view, &item.id, f_schema, f_val);
            rows.extend(render::setting_row(
                s.source.server(),
                &s.settings,
                snapshot,
                &entry,
                theme,
                width,
                popups,
            ));
        }
        if !rows.is_empty() {
            let group_id = format!(
                "server-edit-group-{}",
                group_name.to_ascii_lowercase().replace(' ', "-")
            );
            out = out.child(field::group(
                &group_id,
                Some(&language::tr(&group_name)),
                group_desc.map(language::tr).as_deref(),
                rows,
                theme,
            ));
        }
    }
    out
}

fn server_models_section(s: &State, theme: Theme, item: &ListItem, edit: &EditServerState) -> El {
    let t = theme.palette();
    let models = field(&item.fields, "models")
        .map(|f| f.items.as_slice())
        .unwrap_or_default();
    let existing_ids: HashSet<&str> = models.iter().map(|m| m.id.as_str()).collect();
    let add_label = if edit.adding_models {
        language::desktop("Done", "Listo")
    } else {
        language::desktop("+ Add model", "+ Añadir modelo")
    };
    let head = row()
        .w_full()
        .items_center()
        .gap(10.)
        .px(16.)
        .py(12.)
        .child(
            text(language::tr(language::desktop("Models", "Modelos")))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1),
        )
        .child(
            text(format!("{}", models.len()))
                .font(type_::SMALL)
                .color(t.ink_3),
        )
        .child(el().grow(1.))
        .child(
            field::secondary_button("server-edit-add-model-toggle", add_label, theme).on_press(
                |s: &mut State| {
                    if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                        edit.adding_models = !edit.adding_models;
                        if !edit.adding_models {
                            edit.selected.clear();
                            edit.discovery_error = None;
                        }
                    }
                },
            ),
        );

    let mut card = col().w_full().child(head);
    if edit.adding_models {
        let discovering = s.source.server().discovering_models();
        let profile_id = item.id.clone();
        let base_url = value(&item.fields, "baseUrl")
            .map(|v| v.wire())
            .unwrap_or_default();
        let api_format = value(&item.fields, "apiFormat")
            .map(|v| v.wire())
            .unwrap_or_else(|| "chat".into());
        let api_key_env = value(&item.fields, "apiKeyEnv").map(|v| v.wire());
        let discover_btn = field::secondary_button(
            "server-edit-discover-models",
            if discovering {
                language::desktop("Discovering…", "Descubriendo…")
            } else {
                language::desktop("Discover from server", "Descubrir del servidor")
            },
            theme,
        )
        .disabled(discovering)
        .on_press(move |s: &mut State| {
            if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                edit.discovery_error = None;
            }
            s.source.server_mut().discover_models(DiscoverRequest {
                base_url: base_url.clone(),
                api_format: api_format.clone(),
                api_key_env: api_key_env.clone(),
                api_key: None,
                profile_id: Some(profile_id.clone()),
            });
            if let Some(discovery) = s.source.server_mut().take_discovered() {
                s.settings.servers.on_discovered(discovery);
            }
        });

        let sid_manual = item.id.clone();
        let sid_enter = item.id.clone();
        let mut drawer = col()
            .w_full()
            .gap(10.)
            .px(16.)
            .py(12.)
            .fill(t.surface_sunk)
            .border_sides([1., 0., 0., 0.], t.line_1)
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(discover_btn)
                    .child(
                        text_input(&edit.manual_model, type_::CODE_UI)
                            .key("server-edit-manual-model")
                            .grow(1.)
                            .min_w(0.)
                            .h(30.)
                            .px(8.)
                            .py(5.)
                            .single_line()
                            .label("Model ID")
                            .placeholder(
                                language::desktop(
                                    "Or type a model ID to add (e.g. global.zai.glm-5.4)",
                                    "O escribe un ID de modelo (p. ej. global.zai.glm-5.4)",
                                ),
                                t.ink_3,
                            )
                            .caret(t.ink_1, t.accent_soft)
                            .fill(t.surface_raised)
                            .radius(radius::SM)
                            .border_sides([1., 1., 1., 1.], t.line_2)
                            .on_edit(|s: &mut State| match &mut s.settings.servers.screen {
                                Some(ServerScreen::Edit(edit)) => &mut edit.manual_model,
                                _ => unreachable!("edit screen active"),
                            })
                            .on_key(move |s: &mut State, ev: &rune::KeyEvent, _| {
                                if ev.key == rune::Key::Enter {
                                    add_manual_model_to_server(s, &sid_enter);
                                    return true;
                                }
                                false
                            }),
                    )
                    .child(
                        field::primary_button(
                            "server-edit-manual-add",
                            language::desktop("Add", "Añadir"),
                            t,
                        )
                        .on_press(move |s: &mut State| {
                            add_manual_model_to_server(s, &sid_manual);
                        }),
                    ),
            );
        if let Some(err) = &edit.discovery_error {
            drawer = drawer.child(field::inline_notice(
                "server-edit-discover-error",
                err,
                true,
                t,
            ));
        }
        let available: Vec<DiscoveredModel> = edit
            .discovered
            .iter()
            .filter(|m| !existing_ids.contains(m.id.as_str()))
            .cloned()
            .collect();
        if !available.is_empty() {
            drawer = drawer.child(discovered_models_picker(
                "server-edit",
                &available,
                &edit.selected,
                &edit.model_filter,
                edit.show_all_regions,
                edit.discovery_host.as_deref(),
                t,
                |s| match &mut s.settings.servers.screen {
                    Some(ServerScreen::Edit(edit)) => &mut edit.model_filter,
                    _ => unreachable!("edit screen active"),
                },
                |s, all| {
                    if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                        edit.show_all_regions = all;
                    }
                },
                |s, id| {
                    if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut()
                        && !edit.selected.remove(&id)
                    {
                        edit.selected.insert(id);
                    }
                },
            ));
            let picked_count = edit
                .selected
                .iter()
                .filter(|id| !existing_ids.contains(id.as_str()))
                .count();
            if picked_count > 0 {
                let sid_commit = item.id.clone();
                let btn_label = if language::spanish() {
                    format!(
                        "Añadir {picked_count} {}",
                        if picked_count == 1 {
                            "modelo"
                        } else {
                            "modelos"
                        }
                    )
                } else {
                    format!(
                        "Add {picked_count} {}",
                        if picked_count == 1 { "model" } else { "models" }
                    )
                };
                drawer = drawer.child(row().w_full().child(
                    field::primary_button("server-edit-add-selected", &btn_label, t).on_press(
                        move |s: &mut State| {
                            let writes: Vec<(String, String)> = match &mut s.settings.servers.screen
                            {
                                Some(ServerScreen::Edit(edit)) => {
                                    let list: Vec<(String, String)> = edit
                                        .discovered
                                        .iter()
                                        .filter(|m| edit.selected.contains(&m.id))
                                        .map(|m| {
                                            (
                                                format!(
                                                    "{PROFILES}[{sid_commit}].models[{}]",
                                                    m.id
                                                ),
                                                model_document(m),
                                            )
                                        })
                                        .collect();
                                    edit.selected.clear();
                                    edit.adding_models = false;
                                    list
                                }
                                _ => return,
                            };
                            s.settings.queue_writes(s.source.server_mut(), writes);
                        },
                    ),
                ));
            }
        }
        card = card.child(drawer);
    }

    if !models.is_empty() {
        card = card.child(models_table_header(t, true));
        for model in models {
            card = card.child(model_table_row(&item.id, model, t, true));
        }
    }

    Elevation::Raised.apply(
        card.key("server-edit-models-card")
            .radius(radius::LG)
            .clip_rounded(radius::LG)
            .fill(t.surface_raised),
        theme,
    )
}

fn add_manual_model_to_server(s: &mut State, server_id: &str) {
    let raw = match &mut s.settings.servers.screen {
        Some(ServerScreen::Edit(edit)) => {
            let text = edit.manual_model.text.trim().to_string();
            if text.is_empty() {
                return;
            }
            edit.manual_model = TextEdit::default();
            text
        }
        _ => return,
    };
    let writes: Vec<(String, String)> = raw
        .split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(|id| (format!("{PROFILES}[{server_id}].models[{id}]"), "{}".into()))
        .collect();
    if !writes.is_empty() {
        s.settings.queue_writes(s.source.server_mut(), writes);
    }
}

#[allow(clippy::too_many_arguments)]
fn edit_model_view(
    s: &State,
    theme: Theme,
    snapshot: &Snapshot,
    view: &SettingView,
    schema: &ListSchema,
    server: &ListItem,
    model_id: &str,
    width: f32,
    popups: &mut Vec<El>,
) -> El {
    let t = theme.palette();
    let server_label = value(&server.fields, "label").map_or(server.title.clone(), |v| v.wire());
    let models = field(&server.fields, "models")
        .map(|f| f.items.as_slice())
        .unwrap_or_default();
    let can_remove = models.len() > 1;
    let Some(model) = models.iter().find(|m| m.id == model_id) else {
        return col().child(back_link(
            "server-model-missing-back",
            &server_label,
            theme,
            |s: &mut State| {
                if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                    edit.model = None;
                }
            },
        ));
    };
    let model_fields: &[ListFieldSchema] = schema
        .fields
        .iter()
        .find(|f| f.path == "models")
        .and_then(|f| match &f.kind {
            FieldKind::NestedList { fields, .. } => Some(fields.as_slice()),
            _ => None,
        })
        .unwrap_or_default();

    let mut out = col().key("server-model-page").w_full().gap(16.);
    out = out.child(back_link(
        "server-model-back",
        &server_label,
        theme,
        |s: &mut State| {
            if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                edit.model = None;
            }
        },
    ));

    let sid_probe = server.id.clone();
    let mid_probe = model.id.clone();
    let mut actions = row().items_center().gap(8.).child(
        field::secondary_button(
            "server-model-probe",
            language::desktop("Probe model", "Sondear modelo"),
            theme,
        )
        .on_press(move |s: &mut State| {
            s.source
                .server_mut()
                .probe_harness(&sid_probe, Some(mid_probe.clone()));
        }),
    );
    if can_remove {
        let sid_rm = server.id.clone();
        let mid_rm = model.id.clone();
        actions = actions.child(
            field::danger_button(
                "server-model-remove",
                language::desktop("Remove model", "Quitar modelo"),
                t,
            )
            .on_press(move |s: &mut State| {
                s.settings.set(
                    s.source.server_mut(),
                    &format!("{PROFILES}[{sid_rm}].models[{mid_rm}]"),
                    "",
                );
                if let Some(ServerScreen::Edit(edit)) = s.settings.servers.screen.as_mut() {
                    edit.model = None;
                }
            }),
        );
    }

    let model_label = value(&model.fields, "label")
        .map(|v| v.wire())
        .filter(|s| !s.is_empty() && s != &model.id);
    let mut header_title = row().items_center().gap(10.).flex_wrap();
    if let Some(label) = model_label {
        header_title = header_title
            .child(page_title(&label).color(t.ink_1))
            .child(text(model.id.clone()).font(type_::CODE_UI).color(t.ink_3));
    } else {
        header_title = header_title.child(
            text(model.id.clone())
                .font(rune::tok::TextStyle::new(16., 600.).lh(22.).mono())
                .color(t.ink_1),
        );
    }
    out = out.child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .flex_wrap()
            .child(header_title)
            .child(el().grow(1.))
            .child(actions),
    );

    if let Some(status) = &model.status {
        out = out.child(field::inline_notice(
            "server-model-status",
            status,
            false,
            t,
        ));
    }

    // Build rows for each model field, giving `efforts` interactive level pills + custom input.
    let mut rows: Vec<El> = Vec::new();
    let entry_prefix = format!("{}[{}].models", view.key, server.id);
    let synthetic_list = SettingView {
        key: entry_prefix,
        ..view.clone()
    };
    for f_schema in model_fields {
        if f_schema.hidden {
            continue;
        }
        let fallback_field = ListFieldValue {
            path: f_schema.path.clone(),
            value: SettingValue::Unset,
            explicit: false,
            effective: None,
            choices: vec![],
            items: vec![],
        };
        let f_val = model
            .fields
            .iter()
            .find(|fv| fv.path == f_schema.path)
            .unwrap_or(&fallback_field);

        if f_schema.path == "contextWindow" || f_schema.path == "maxOutput" {
            let presets = if f_schema.path == "contextWindow" {
                CONTEXT_PRESETS
            } else {
                OUTPUT_PRESETS
            };
            rows.push(token_limit_editor_row(
                &s.settings,
                &server.id,
                &model.id,
                f_schema,
                f_val,
                presets,
                t,
            ));
            continue;
        }
        if f_schema.path == "efforts" {
            rows.push(efforts_editor_row(
                &server.id, &model.id, f_schema, f_val, t,
            ));
            continue;
        }
        let entry = render::entry_view(&synthetic_list, &model.id, f_schema, f_val);
        rows.extend(render::setting_row(
            s.source.server(),
            &s.settings,
            snapshot,
            &entry,
            theme,
            width,
            popups,
        ));
    }
    out = out.child(field::group(
        "server-model-fields",
        Some(language::desktop("Model settings", "Ajustes del modelo")),
        None,
        rows,
        theme,
    ));

    if !model.resolved.is_empty() {
        let resolved_rows: Vec<El> = model
            .resolved
            .iter()
            .map(|r| {
                row()
                    .w_full()
                    .items_center()
                    .gap(12.)
                    .px(16.)
                    .py(10.)
                    .child(
                        text(r.label.clone())
                            .font(type_::CODE_UI)
                            .color(t.ink_2)
                            .w(180.)
                            .min_w(180.),
                    )
                    .child(
                        text(r.value.clone())
                            .font(type_::UI_MEDIUM)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(text(r.origin.clone()).font(type_::SMALL).color(t.ink_3))
            })
            .collect();
        out = out.child(field::group(
            "server-model-resolved",
            Some(language::desktop("In force", "En vigor")),
            None,
            resolved_rows,
            theme,
        ));
    }

    let _ = VecDeque::<()>::new();
    out
}

fn token_limit_editor_row(
    ui: &super::Ui,
    server_id: &str,
    model_id: &str,
    schema: &ListFieldSchema,
    field_val: &ListFieldValue,
    presets: &[(&str, u64)],
    t: moxen_ui::Palette,
) -> El {
    let setting_key = format!("{PROFILES}[{server_id}].models[{model_id}].{}", schema.path);
    let current_num = match &field_val.value {
        SettingValue::Number(n) => Some(*n as u64),
        SettingValue::Unset => field_val.effective.as_ref().and_then(|e| match &e.value {
            SettingValue::Number(n) => Some(*n as u64),
            _ => None,
        }),
        _ => None,
    };
    let explicit = field_val.explicit;
    let starting = if explicit {
        field_val.value.wire()
    } else {
        String::new()
    };
    let draft = ui
        .drafts
        .get(&setting_key)
        .cloned()
        .unwrap_or_else(|| TextEdit::new(starting.clone()));
    let placeholder = match &field_val.effective {
        Some(eff) => format!(
            "{} ({})",
            tokens(Some(eff.value.clone())),
            language::tr(&eff.origin)
        ),
        None => language::desktop("Server default", "Por defecto").into(),
    };

    let mut chips = row().items_center().gap(6.).flex_wrap();
    for (label, value) in presets {
        let active = explicit && current_num == Some(*value);
        let key_owned = setting_key.clone();
        let val_str = value.to_string();
        chips = chips.child(
            button(
                row().h(24.).px(8.).items_center().radius(radius::SM),
                &format!("server-model-{}-{label}", schema.path),
                label,
                t,
            )
            .fill(if active {
                t.accent_soft
            } else {
                t.surface_sunk
            })
            .border_sides([1., 1., 1., 1.], if active { t.accent } else { t.line_1 })
            .checked(active)
            .on_press(move |s: &mut State| {
                s.settings.drafts.remove(&key_owned);
                s.settings.set(s.source.server_mut(), &key_owned, &val_str);
            })
            .child(text(*label).font(type_::CODE_UI).color(if active {
                t.accent_ink
            } else {
                t.ink_2
            })),
        );
    }
    let key_edit = setting_key.clone();
    let key_enter = setting_key.clone();
    let starting_edit = starting.clone();
    let input = text_input(&draft, type_::CODE_UI)
        .key(format!("server-model-{}-input", schema.path))
        .w(150.)
        .h(26.)
        .px(8.)
        .py(4.)
        .single_line()
        .label(&schema.label)
        .placeholder(&placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border_sides([1., 1., 1., 1.], t.line_2)
        .on_edit(move |s: &mut State| {
            s.settings
                .drafts
                .entry(key_edit.clone())
                .or_insert_with(|| TextEdit::new(starting_edit.clone()))
        })
        .on_key(move |s: &mut State, ev: &rune::KeyEvent, _| {
            if ev.key == rune::Key::Enter {
                let text = s
                    .settings
                    .drafts
                    .get(&key_enter)
                    .map(|e| e.text.trim().to_string())
                    .unwrap_or_default();
                s.settings.drafts.remove(&key_enter);
                s.settings.set(s.source.server_mut(), &key_enter, &text);
                return true;
            }
            false
        });
    chips = chips.child(input);
    if explicit {
        let key_clear = setting_key.clone();
        chips = chips.child(
            button(
                row().h(24.).px(6.).items_center().radius(radius::SM),
                &format!("server-model-{}-clear", schema.path),
                "Reset",
                t,
            )
            .on_press(move |s: &mut State| {
                s.settings.drafts.remove(&key_clear);
                s.settings.set(s.source.server_mut(), &key_clear, "");
            })
            .child(
                text(language::desktop("Reset", "Restablecer"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            ),
        );
    }
    field::set_row(
        &format!("server-model-{}-row", schema.path),
        &language::tr(&schema.label),
        Some(&language::tr(&schema.description)),
        chips,
        true,
        false,
        t,
    )
}

fn efforts_editor_row(
    server_id: &str,
    model_id: &str,
    schema: &ListFieldSchema,
    field_val: &ListFieldValue,
    t: moxen_ui::Palette,
) -> El {
    let current: Vec<String> = field_val
        .value
        .wire()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    let setting_key = format!("{PROFILES}[{server_id}].models[{model_id}].efforts");
    let mut chips = row().gap(6.).flex_wrap();
    for level in EFFORT_LEVELS {
        let on = current.iter().any(|c| c == level);
        let key_owned = setting_key.clone();
        let current_owned = current.clone();
        let lvl = (*level).to_string();
        chips = chips.child(
            button(
                row().h(24.).px(9.).items_center().radius(radius::SM),
                &format!("server-model-effort-{level}"),
                level,
                t,
            )
            .fill(if on { t.accent_soft } else { t.surface_sunk })
            .border_sides([1., 1., 1., 1.], if on { t.accent } else { t.line_1 })
            .checked(on)
            .on_press(move |s: &mut State| {
                let mut next = current_owned.clone();
                if let Some(pos) = next.iter().position(|c| c == &lvl) {
                    next.remove(pos);
                } else {
                    next.push(lvl.clone());
                }
                // Keep canonical effort levels in canonical order, custom words after.
                next.sort_by_key(|w| {
                    EFFORT_LEVELS
                        .iter()
                        .position(|known| known == w)
                        .unwrap_or(EFFORT_LEVELS.len())
                });
                s.settings
                    .set(s.source.server_mut(), &key_owned, &next.join(", "));
            })
            .child(text(*level).font(type_::CODE_UI).color(if on {
                t.accent_ink
            } else {
                t.ink_2
            })),
        );
    }
    // Surface any non-standard effort words (such as Bedrock GLM 5.4's `highest`) as removable chips.
    for custom in current
        .iter()
        .filter(|w| !EFFORT_LEVELS.contains(&w.as_str()))
    {
        let key_owned = setting_key.clone();
        let current_owned = current.clone();
        let drop_word = custom.clone();
        chips = chips.child(field::chip(
            &format!("server-model-effort-custom-{custom}"),
            custom,
            t,
            move |s: &mut State| {
                let next: Vec<String> = current_owned
                    .iter()
                    .filter(|w| *w != &drop_word)
                    .cloned()
                    .collect();
                s.settings
                    .set(s.source.server_mut(), &key_owned, &next.join(", "));
            },
        ));
    }
    field::set_row(
        "server-model-efforts-row",
        &language::tr(&schema.label),
        Some(&language::tr(&schema.description)),
        chips,
        true,
        false,
        t,
    )
}
