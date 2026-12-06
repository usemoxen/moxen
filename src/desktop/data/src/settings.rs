//! The settings surface, decoded from the server's settings table.
//!
//! The server owns every setting (`core/configschema.ts`): `settings.read`
//! answers with each descriptor and its current value, and the window renders
//! from that answer — never from a key list of its own. Scalar edits go back
//! through `settings.set`, list entries through structured keys on the same
//! command (`key[<id>].<field>`), entry copies through `settings.duplicate`.
//! Harness probes, MCP tests, skills, memory, remote access and updates ride
//! on their own queries and commands; their answers are decoded here too.
//!
//! Secrets never come back in the clear: a secret setting reads as a keychain
//! reference (or unset), and secret pair values as `KEY=<hidden>`. Display
//! helpers below keep it that way — they name a stored key, never its value.

use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn boolean(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

/// The sections a settings page shows, in the server table's own order
/// (`SETTING_SECTIONS` in `core/configschema.ts`). The labels are display
/// words, like the TUI's `SECTION_LABEL`; anything the snapshot carries that
/// is not listed here renders at the end, so a newer server's section still
/// shows up.
pub const SETTING_SECTIONS: [(&str, &str); 18] = [
    ("general", "General"),
    ("defaults", "Defaults"),
    ("sessions", "Sessions"),
    ("long-threads", "Long threads"),
    ("agent", "Agent context"),
    ("memory", "Memory"),
    ("interface", "Interface"),
    ("git", "Git and forges"),
    ("provider:claude", "Claude Code"),
    ("provider:opencode", "OpenCode"),
    ("provider:codex", "Codex"),
    ("provider:antigravity", "Antigravity"),
    ("provider:vibe", "Mistral Vibe"),
    ("provider:chatgpt", "ChatGPT"),
    ("provider:acp", "ACP"),
    ("provider:harness", "Moxen Harness"),
    ("mcp", "MCP servers"),
    ("skills", "Skills"),
];

pub fn section_label(section: &str) -> &str {
    SETTING_SECTIONS
        .iter()
        .find(|(id, _)| *id == section)
        .map_or(section, |(_, label)| label)
}

pub fn section_order(section: &str) -> usize {
    SETTING_SECTIONS
        .iter()
        .position(|(id, _)| *id == section)
        .unwrap_or(SETTING_SECTIONS.len())
}

/// The value the server reports for one setting.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    Text(String),
    Number(f64),
    Flag(bool),
    Unset,
}

impl SettingValue {
    pub fn from_json(value: &Value) -> Self {
        if let Some(text) = value.as_str() {
            if text.is_empty() {
                Self::Unset
            } else {
                Self::Text(text.into())
            }
        } else if let Some(number) = value.as_f64() {
            Self::Number(number)
        } else if let Some(flag) = value.as_bool() {
            Self::Flag(flag)
        } else {
            Self::Unset
        }
    }

    /// The value as `settings.set` takes it: an empty string resets to default.
    pub fn wire(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Number(number) => {
                if number.fract() == 0. && number.abs() < 1e15 {
                    format!("{}", *number as i64)
                } else {
                    format!("{number}")
                }
            }
            Self::Flag(flag) => flag.to_string(),
            Self::Unset => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub description: Option<String>,
}

fn choices(value: &Value) -> Vec<Choice> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|choice| {
            if boolean(choice, "hidden") == Some(true) {
                return None;
            }
            Some(Choice {
                value: text(choice, "value")?,
                label: text(choice, "label").unwrap_or_default(),
                description: text(choice, "description"),
            })
        })
        .collect()
}

/// One setting's editor kind, as its descriptor's `kind` says.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingKind {
    Enum(Vec<Choice>),
    Boolean,
    Secret,
    Text {
        multiline: bool,
    },
    Catalog {
        source: CatalogSource,
        provider_kind: Option<String>,
        provider_key: Option<String>,
        provider_kinds: Vec<String>,
    },
    ModelPrices {
        provider_kind: Option<String>,
    },
    /// `source: mcp-server` — the MCP servers one provider gets, as a
    /// checklist of the `mcpServers` entries; the value holds the names
    /// switched off, comma-separated.
    McpAccess,
    /// `source: web-order` — the order a provider's model should try its
    /// web tools in; a ranked list of ids, reordered by the client.
    WebOrder {
        web: Option<String>,
    },
    /// `source: native-tools` — the provider's own tools this setting can
    /// switch off; the value holds the names switched off.
    NativeTools {
        tools: Vec<NativeTool>,
    },
    /// `source: model-overrides` — the per-model hand-off and compaction
    /// choices of one provider, edited model by model.
    ModelOverrides {
        provider_kind: Option<String>,
    },
    Integer {
        min: f64,
        max: f64,
        unit: Option<String>,
        /// The server marks sizes a model counts in powers of two: `128K`
        /// rather than `131,072`.
        binary: bool,
    },
    Duration(Vec<String>),
    Line(Vec<String>),
    List(ListSchema),
    /// A kind this client does not edit (a web order, a model map): drawn
    /// read-only from the snapshot's own words.
    Other(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CatalogSource {
    Provider,
    Model,
    Effort,
}

impl SettingKind {
    fn from_json(kind: &Value) -> Self {
        let typed = kind.get("type").and_then(Value::as_str).unwrap_or_default();
        match typed {
            "enum" => Self::Enum(choices(&kind["choices"])),
            "boolean" => Self::Boolean,
            "secret" => Self::Secret,
            "string" => match kind["source"].as_str() {
                Some("provider" | "model" | "effort") => Self::Catalog {
                    source: match kind["source"].as_str() {
                        Some("provider") => CatalogSource::Provider,
                        Some("model") => CatalogSource::Model,
                        _ => CatalogSource::Effort,
                    },
                    provider_kind: text(kind, "providerKind"),
                    provider_key: text(kind, "providerKey"),
                    provider_kinds: strings(&kind["providerKinds"]),
                },
                Some("model-prices") => Self::ModelPrices {
                    provider_kind: text(kind, "providerKind"),
                },
                Some("mcp-server") => Self::McpAccess,
                Some("web-order") => Self::WebOrder {
                    web: text(kind, "web"),
                },
                Some("native-tools") => Self::NativeTools {
                    tools: kind
                        .get("tools")
                        .and_then(Value::as_array)
                        .map(|tools| tools.iter().filter_map(NativeTool::from_json).collect())
                        .unwrap_or_default(),
                },
                Some("model-overrides") => Self::ModelOverrides {
                    provider_kind: text(kind, "providerKind"),
                },
                _ => Self::Text {
                    multiline: boolean(kind, "multiline").unwrap_or(false),
                },
            },
            "integer" => Self::Integer {
                min: number(kind, "min").unwrap_or(f64::MIN),
                max: number(kind, "max").unwrap_or(f64::MAX),
                unit: text(kind, "unit"),
                binary: boolean(kind, "binary").unwrap_or(false),
            },
            "duration" => Self::Duration(strings(&kind["presets"])),
            "line" => Self::Line(strings(&kind["presets"])),
            "list" => Self::List(ListSchema::from_json(kind)),
            other => Self::Other(other.into()),
        }
    }

    /// Whether the kind can hold a credential: its value is never shown.
    pub fn is_secret(&self) -> bool {
        matches!(self, Self::Secret)
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// One of the provider's own tools a `native-tools` setting can switch off.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeTool {
    pub name: String,
    pub label: String,
    pub group: String,
    pub summary: String,
    /// Why it cannot be switched off, when it cannot.
    pub disabled_reason: Option<String>,
}

impl NativeTool {
    fn from_json(tool: &Value) -> Option<Self> {
        Some(Self {
            name: text(tool, "name")?,
            label: text(tool, "label").unwrap_or_default(),
            group: text(tool, "group").unwrap_or_default(),
            summary: text(tool, "summary").unwrap_or_default(),
            disabled_reason: text(tool, "disabledReason"),
        })
    }
}

/// One tool a web order can rank, as the setting's `order` carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct WebToolEntry {
    pub id: String,
    pub label: String,
    pub summary: String,
    /// Why it cannot be used for this provider right now, or None.
    pub locked: Option<String>,
}

impl WebToolEntry {
    fn from_json(entry: &Value) -> Option<Self> {
        Some(Self {
            id: text(entry, "id")?,
            label: text(entry, "label").unwrap_or_default(),
            summary: text(entry, "summary").unwrap_or_default(),
            locked: text(entry, "locked"),
        })
    }
}

/// One server-supplied endpoint preset for `providers.harness.profiles`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderPreset {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub api_format: String,
    pub base_url: String,
    pub key_env: Option<String>,
    pub profile_id: String,
}

impl ProviderPreset {
    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            id: text(value, "id")?,
            label: text(value, "label")?,
            hint: text(value, "hint").unwrap_or_default(),
            api_format: text(value, "apiFormat").unwrap_or_else(|| "chat".into()),
            base_url: text(value, "baseUrl").unwrap_or_default(),
            key_env: text(value, "keyEnv"),
            profile_id: text(value, "profileId").unwrap_or_else(|| "server".into()),
        })
    }
}

/// The schema of a list setting (`providers.harness.profiles`, `mcpServers`),
/// as the descriptor carries it.
#[derive(Clone, Debug, PartialEq)]
pub struct ListSchema {
    pub noun: String,
    pub actions: Vec<String>,
    pub presets: Vec<ProviderPreset>,
    pub fields: Vec<ListFieldSchema>,
}

impl ListSchema {
    fn from_json(kind: &Value) -> Self {
        Self {
            noun: text(kind, "noun").unwrap_or_else(|| "entry".into()),
            actions: kind
                .get("actions")
                .and_then(Value::as_array)
                .map(|actions| {
                    actions
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            presets: kind
                .get("presets")
                .and_then(Value::as_array)
                .map(|presets| {
                    presets
                        .iter()
                        .filter_map(ProviderPreset::from_json)
                        .collect()
                })
                .unwrap_or_default(),
            fields: kind
                .get("fields")
                .and_then(Value::as_array)
                .map(|fields| {
                    fields
                        .iter()
                        .filter_map(ListFieldSchema::from_json)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// One field of a list schema: where it draws its label and editor from.
#[derive(Clone, Debug, PartialEq)]
pub struct ListFieldSchema {
    pub path: String,
    pub label: String,
    pub description: String,
    pub group: String,
    pub group_description: Option<String>,
    pub hidden: bool,
    pub kind: FieldKind,
    pub visible_when: Option<(String, Vec<String>)>,
}

impl ListFieldSchema {
    fn from_json(field: &Value) -> Option<Self> {
        Some(Self {
            path: text(field, "path")?,
            label: text(field, "label").unwrap_or_default(),
            description: text(field, "description").unwrap_or_default(),
            group: text(field, "group").unwrap_or_default(),
            group_description: text(field, "groupDescription"),
            hidden: boolean(field, "hidden").unwrap_or(false),
            kind: FieldKind::from_json(field.get("kind")?),
            visible_when: field.get("visibleWhen").and_then(|rule| {
                Some((
                    text(rule, "path")?,
                    rule.get("in")?
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect(),
                ))
            }),
        })
    }
}

/// A list field's editor kind, including any bounds the server describes.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    Text {
        multiline: bool,
        placeholder: Option<String>,
    },
    Integer {
        min: Option<f64>,
        max: Option<f64>,
    },
    Number {
        min: Option<f64>,
        max: Option<f64>,
    },
    Boolean,
    Secret,
    Enum(Vec<Choice>),
    Words {
        choices: Vec<Choice>,
    },
    Pairs {
        secret: bool,
    },
    NestedList {
        noun: String,
        fields: Vec<ListFieldSchema>,
    },
    Effort,
    Other(String),
}

impl FieldKind {
    fn from_json(kind: &Value) -> Self {
        match kind.get("type").and_then(Value::as_str).unwrap_or_default() {
            "string" => Self::Text {
                multiline: boolean(kind, "multiline").unwrap_or(false),
                placeholder: text(kind, "placeholder"),
            },
            "integer" => Self::Integer {
                min: number(kind, "min"),
                max: number(kind, "max"),
            },
            "number" => Self::Number {
                min: number(kind, "min"),
                max: number(kind, "max"),
            },
            "boolean" => Self::Boolean,
            "secret" => Self::Secret,
            "enum" => Self::Enum(choices(&kind["choices"])),
            "words" => Self::Words {
                choices: choices(&kind["choices"]),
            },
            "pairs" => Self::Pairs {
                secret: boolean(kind, "secret").unwrap_or(false),
            },
            "list" => Self::NestedList {
                noun: text(kind, "noun").unwrap_or_else(|| "entry".into()),
                fields: kind
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(|fields| {
                        fields
                            .iter()
                            .filter_map(ListFieldSchema::from_json)
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            "effort" => Self::Effort,
            other => Self::Other(other.into()),
        }
    }

    pub fn is_secret(&self) -> bool {
        matches!(self, Self::Secret | Self::Pairs { secret: true })
    }
}

/// What applies while a setting is unset, in the page's own words.
#[derive(Clone, Debug, PartialEq)]
pub struct Effective {
    pub value: SettingValue,
    pub label: String,
    pub origin: Option<String>,
}

impl Effective {
    fn from_json(value: &Value) -> Option<Self> {
        let value = value.get("effective")?;
        if value.is_null() {
            return None;
        }
        Some(Self {
            value: SettingValue::from_json(&value["value"]),
            label: text(value, "label").unwrap_or_default(),
            origin: text(value, "origin"),
        })
    }
}

/// One row of a settings page.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingView {
    pub key: String,
    pub label: String,
    pub description: String,
    pub section: String,
    pub group: Option<String>,
    pub kind: SettingKind,
    pub default: SettingValue,
    pub applies_at: Option<&'static str>,
    pub hidden: bool,
    /// The descriptor's own visibility rule; a client checks it through
    /// `visible` against the snapshot it belongs to.
    pub visible_when: Option<(String, Vec<String>)>,
    pub value: SettingValue,
    pub explicit: bool,
    pub unavailable: Option<String>,
    pub effective: Option<Effective>,
    pub in_force: Option<String>,
    pub items: Vec<ListItem>,
    /// For a web order: the tools it can rank, with the ones this provider
    /// cannot use marked. Empty for every other kind.
    pub order: Vec<WebToolEntry>,
    pub shipped_prices: BTreeMap<String, ModelPrice>,
}

/// USD per million tokens for one model; any field may be absent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModelPrice {
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
}

impl ModelPrice {
    fn from_json(value: &Value) -> Self {
        Self {
            input: number(value, "input"),
            output: number(value, "output"),
            cache_read: number(value, "cacheRead"),
            cache_write: number(value, "cacheWrite"),
        }
    }

    pub fn any(self) -> bool {
        self.input.is_some()
            || self.output.is_some()
            || self.cache_read.is_some()
            || self.cache_write.is_some()
    }

    pub fn field(self, field: ModelPriceField) -> Option<f64> {
        match field {
            ModelPriceField::Input => self.input,
            ModelPriceField::Output => self.output,
            ModelPriceField::CacheRead => self.cache_read,
            ModelPriceField::CacheWrite => self.cache_write,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelPriceField {
    Input,
    Output,
    CacheRead,
    CacheWrite,
}

impl ModelPriceField {
    pub const ALL: [Self; 4] = [Self::Input, Self::Output, Self::CacheRead, Self::CacheWrite];

    pub fn leaf(self) -> &'static str {
        match self {
            Self::Input => "modelInputPrices",
            Self::Output => "modelOutputPrices",
            Self::CacheRead => "modelCacheReadPrices",
            Self::CacheWrite => "modelCacheWritePrices",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Input => "mp.field.input",
            Self::Output => "mp.field.output",
            Self::CacheRead => "mp.field.cacheRead",
            Self::CacheWrite => "mp.field.cacheWrite",
        }
    }
}

/// One model row in the per-model prices editor.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPriceEntry {
    pub slug: String,
    pub name: String,
    pub offered: bool,
    pub custom: ModelPrice,
    pub shipped: ModelPrice,
}

fn shipped_prices_from_json(value: Option<&Value>) -> BTreeMap<String, ModelPrice> {
    let Some(map) = value.and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    map.iter()
        .map(|(slug, row)| (slug.clone(), ModelPrice::from_json(row)))
        .collect()
}

pub fn format_usd(usd: f64) -> String {
    format!("${}", SettingValue::Number(usd).wire())
}

pub fn parse_price_map(text: &str) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = Vec::new();
    for part in text.split(['\n', ',']) {
        let Some((slug, raw)) = part.rsplit_once('=') else {
            continue;
        };
        let slug = slug.trim();
        let raw = raw.trim();
        if slug.is_empty() || raw.is_empty() {
            continue;
        }
        if let Ok(value) = raw.parse::<f64>()
            && value.is_finite()
            && value >= 0.
        {
            if let Some(existing) = out.iter_mut().find(|(k, _)| k == slug) {
                existing.1 = value;
            } else {
                out.push((slug.to_string(), value));
            }
        }
    }
    out
}

pub fn format_price_map(entries: &[(String, f64)]) -> String {
    entries
        .iter()
        .map(|(slug, price)| format!("{slug}={}", SettingValue::Number(*price).wire()))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn with_model_price(current: &str, slug: &str, next: Option<f64>) -> String {
    let mut entries = parse_price_map(current);
    match next {
        None => entries.retain(|(k, _)| k != slug),
        Some(value) => {
            if let Some(existing) = entries.iter_mut().find(|(k, _)| k == slug) {
                existing.1 = value;
            } else {
                entries.push((slug.to_string(), value));
            }
        }
    }
    format_price_map(&entries)
}

pub fn parse_usd_input(raw: &str) -> Result<Option<f64>, String> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let value: f64 = trimmed
        .parse()
        .map_err(|_| crate::language::message("mp.invalidPrice").to_string())?;
    if !value.is_finite() || value < 0. {
        return Err(crate::language::message("mp.invalidPrice").to_string());
    }
    Ok(Some(value))
}

pub fn model_price_entries(
    view: &SettingView,
    snapshot: Option<&Snapshot>,
    catalog: Option<&crate::catalog::Catalog>,
    provider_kind: Option<&str>,
) -> Vec<ModelPriceEntry> {
    let prefix = view
        .key
        .rfind('.')
        .map(|at| &view.key[..=at])
        .unwrap_or_default();
    let read_map = |field: ModelPriceField| -> HashMap<String, f64> {
        let raw = if field == ModelPriceField::Input {
            view.value.wire()
        } else {
            snapshot
                .and_then(|snap| snap.find(&format!("{prefix}{}", field.leaf())))
                .map(|entry| entry.value.wire())
                .unwrap_or_default()
        };
        parse_price_map(&raw).into_iter().collect()
    };
    let inputs = read_map(ModelPriceField::Input);
    let outputs = read_map(ModelPriceField::Output);
    let cache_reads = read_map(ModelPriceField::CacheRead);
    let cache_writes = read_map(ModelPriceField::CacheWrite);
    let custom_of = |slug: &str| ModelPrice {
        input: inputs.get(slug).copied(),
        output: outputs.get(slug).copied(),
        cache_read: cache_reads.get(slug).copied(),
        cache_write: cache_writes.get(slug).copied(),
    };
    let shipped_of = |slug: &str| view.shipped_prices.get(slug).copied().unwrap_or_default();

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(catalog) = catalog {
        for provider in &catalog.providers {
            if provider_kind.is_some_and(|kind| provider.settings_kind() != kind) {
                continue;
            }
            let mut models: Vec<_> = provider.models.iter().collect();
            models.sort_by_key(|model| !model.default);
            for model in models {
                if model.hidden || !seen.insert(model.slug.clone()) {
                    continue;
                }
                out.push(ModelPriceEntry {
                    custom: custom_of(&model.slug),
                    shipped: shipped_of(&model.slug),
                    slug: model.slug.clone(),
                    name: model.name.clone(),
                    offered: true,
                });
            }
        }
    }
    let known = catalog.is_some();
    let mut named: Vec<String> = inputs
        .keys()
        .chain(outputs.keys())
        .chain(cache_reads.keys())
        .chain(cache_writes.keys())
        .cloned()
        .collect();
    named.sort();
    named.dedup();
    for slug in named {
        if seen.insert(slug.clone()) {
            out.push(ModelPriceEntry {
                custom: custom_of(&slug),
                shipped: shipped_of(&slug),
                name: if known {
                    format!("{slug} (not offered)")
                } else {
                    slug.clone()
                },
                slug,
                offered: !known,
            });
        }
    }
    out
}

pub fn custom_price_model_count(view: &SettingView, snapshot: Option<&Snapshot>) -> usize {
    let prefix = view
        .key
        .rfind('.')
        .map(|at| &view.key[..=at])
        .unwrap_or_default();
    let mut slugs = std::collections::HashSet::new();
    for field in ModelPriceField::ALL {
        let raw = if field == ModelPriceField::Input {
            view.value.wire()
        } else {
            snapshot
                .and_then(|snap| snap.find(&format!("{prefix}{}", field.leaf())))
                .map(|entry| entry.value.wire())
                .unwrap_or_default()
        };
        for (slug, _) in parse_price_map(&raw) {
            slugs.insert(slug);
        }
    }
    slugs.len()
}

impl SettingView {
    pub fn modified(&self) -> bool {
        self.value != SettingValue::Unset
            && self.value != self.default
            && (self.explicit || self.default != SettingValue::Unset)
    }

    fn from_json(view: &Value) -> Option<Self> {
        let descriptor = view.get("descriptor")?;
        Some(Self {
            key: text(descriptor, "key")?,
            label: text(descriptor, "label").unwrap_or_default(),
            description: text(descriptor, "description").unwrap_or_default(),
            section: text(descriptor, "section").unwrap_or_else(|| "general".into()),
            group: text(descriptor, "group"),
            kind: {
                let mut kind = SettingKind::from_json(descriptor.get("kind")?);
                // Older wire descriptors omit the unit on token counts. Keep that
                // presentation metadata here without changing the server contract.
                if let SettingKind::Integer { unit, binary, .. } = &mut kind
                    && unit.is_none()
                    && (*binary || descriptor["key"] == "providers.harness.keepRecentTokens")
                {
                    *unit = Some("tokens".into());
                }
                kind
            },
            default: SettingValue::from_json(&descriptor["defaultValue"]),
            applies_at: match descriptor["appliesAt"].as_str() {
                Some("next-session") => Some("next session"),
                Some("provider-restart") => Some("restarts OpenCode"),
                Some("server-restart") => Some("next server start"),
                _ => None,
            },
            hidden: boolean(descriptor, "hidden").unwrap_or(false),
            visible_when: text(&descriptor["visibleWhen"], "key")
                .map(|key| (key, strings(&descriptor["visibleWhen"]["in"]))),
            value: view
                .get("value")
                .map_or(SettingValue::Unset, SettingValue::from_json),
            explicit: boolean(view, "explicit").unwrap_or(false),
            unavailable: text(view, "unavailable"),
            effective: Effective::from_json(view),
            in_force: text(view, "inForce"),
            items: view
                .get("items")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(ListItem::from_json).collect())
                .unwrap_or_default(),
            order: view
                .get("order")
                .and_then(Value::as_array)
                .map(|entries| entries.iter().filter_map(WebToolEntry::from_json).collect())
                .unwrap_or_default(),
            shipped_prices: shipped_prices_from_json(view.get("shippedPrices")),
        })
    }

    /// The schema field for a list entry's value row, if the setting is a list.
    pub fn field_schema(&self, path: &str) -> Option<&ListFieldSchema> {
        match &self.kind {
            SettingKind::List(schema) => schema.fields.iter().find(|field| field.path == path),
            _ => None,
        }
    }

    pub fn visible(&self, snapshot: &Snapshot) -> bool {
        !self.hidden
            && self.visible_when.as_ref().is_none_or(|(key, allowed)| {
                let value = snapshot
                    .find(key)
                    .map_or(String::new(), |view| view.value.wire());
                allowed.contains(&value)
            })
    }
}

/// One entry of a list setting: a Harness profile, an MCP server.
#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub status: Option<String>,
    pub fields: Vec<ListFieldValue>,
    pub resolved: Vec<ResolvedRow>,
}

impl ListItem {
    fn from_json(item: &Value) -> Option<Self> {
        Some(Self {
            id: text(item, "id")?,
            title: text(item, "title").unwrap_or_default(),
            summary: text(item, "summary").unwrap_or_default(),
            status: text(item, "status"),
            fields: item
                .get("fields")
                .and_then(Value::as_array)
                .map(|fields| {
                    fields
                        .iter()
                        .filter_map(ListFieldValue::from_json)
                        .collect()
                })
                .unwrap_or_default(),
            resolved: item
                .get("resolved")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(ResolvedRow::from_json).collect())
                .unwrap_or_default(),
        })
    }

    /// The entry's value at a schema path (`visibleWhen` reads through this).
    /// Nested list fields read as the ids they hold.
    pub fn lookup(&self, path: &str) -> String {
        self.fields
            .iter()
            .find(|field| field.path == path)
            .map_or(String::new(), |field| match &field.value {
                SettingValue::Text(text) => text.clone(),
                SettingValue::Number(number) => SettingValue::Number(*number).wire(),
                SettingValue::Flag(flag) => flag.to_string(),
                SettingValue::Unset => String::new(),
            })
    }

    /// Whether a schema field shows for this entry (`visibleWhen`).
    pub fn shows(&self, schema: &ListFieldSchema) -> bool {
        match &schema.visible_when {
            None => true,
            Some((path, within)) => within.iter().any(|each| *each == self.lookup(path)),
        }
    }
}

/// One entry field's value, joined to its schema by path.
#[derive(Clone, Debug, PartialEq)]
pub struct ListFieldValue {
    pub path: String,
    pub value: SettingValue,
    pub explicit: bool,
    pub effective: Option<ListEffective>,
    pub choices: Vec<Choice>,
    pub items: Vec<ListItem>,
}

impl ListFieldValue {
    fn from_json(field: &Value) -> Option<Self> {
        Some(Self {
            path: text(field, "path")?,
            value: field
                .get("value")
                .map_or(SettingValue::Unset, SettingValue::from_json),
            explicit: boolean(field, "explicit").unwrap_or(false),
            effective: field
                .get("effective")
                .filter(|effective| !effective.is_null())
                .map(|effective| ListEffective {
                    value: effective
                        .get("value")
                        .map_or(SettingValue::Unset, SettingValue::from_json),
                    origin: text(effective, "origin").unwrap_or_default(),
                }),
            choices: choices(&field["choices"]),
            items: field
                .get("items")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(ListItem::from_json).collect())
                .unwrap_or_default(),
        })
    }
}

/// What applies to a list field and where it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct ListEffective {
    pub value: SettingValue,
    pub origin: String,
}

/// A read-only row under an entry: what is in force and why.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedRow {
    pub label: String,
    pub value: String,
    pub origin: String,
}

impl ResolvedRow {
    fn from_json(row: &Value) -> Option<Self> {
        Some(Self {
            label: text(row, "label").unwrap_or_default(),
            value: text(row, "value").unwrap_or_default(),
            origin: text(row, "origin").unwrap_or_default(),
        })
    }
}

/// What `settings.read` (and a successful `settings.set`) answers with.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub path: String,
    pub exists: bool,
    pub settings: Vec<SettingView>,
    /// Independent per-profile settings keyed by canonical `instanceId`
    /// (`claude/<id>`, `chatgpt/<id>`, `antigravity/<id>`).
    pub account_settings: BTreeMap<String, Vec<SettingView>>,
}

impl Snapshot {
    pub fn from_json(value: &Value) -> Option<Self> {
        let account_settings = value
            .get("accountSettings")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(instance_id, entries)| {
                        let views = entries
                            .as_array()
                            .map(|items| items.iter().filter_map(SettingView::from_json).collect())
                            .unwrap_or_default();
                        (instance_id.clone(), views)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            path: text(value, "path").unwrap_or_default(),
            exists: boolean(value, "exists").unwrap_or(false),
            settings: value
                .get("settings")
                .and_then(Value::as_array)
                .map(|settings| settings.iter().filter_map(SettingView::from_json).collect())
                .unwrap_or_default(),
            account_settings,
        })
    }

    pub fn find(&self, key: &str) -> Option<&SettingView> {
        self.settings
            .iter()
            .find(|view| view.key == key)
            .or_else(|| {
                self.account_settings
                    .values()
                    .flat_map(|views| views.iter())
                    .find(|view| view.key == key)
            })
    }

    /// The sections the snapshot covers, in page order, skipping empties.
    /// `skills` is always last: it holds the manager even when the table has
    /// no row on it, like the TUI's page.
    pub fn sections(&self) -> Vec<&str> {
        let mut order: Vec<(&str, usize)> = vec![];
        for view in &self.settings {
            if view.hidden
                || view.section == "skills"
                || order.iter().any(|(section, _)| *section == view.section)
            {
                continue;
            }
            order.push((view.section.as_str(), section_order(&view.section)));
        }
        order.sort_by_key(|(_, at)| *at);
        let mut out: Vec<&str> = order.into_iter().map(|(section, _)| section).collect();
        if !out.contains(&"skills") {
            out.push("skills");
        }
        out
    }
}

/// The value as the row draws it. A secret is never its value: only whether
/// one is stored. Secret pair lines (`KEY=<hidden>`) pass through opaquely —
/// the names are the server's, the values never leave it.
pub fn display_value(view: &SettingView) -> String {
    if view.kind.is_secret() {
        return display_secret(&view.value, view.explicit);
    }
    display_scalar(&view.value)
}

/// A list field's value as its row draws it. A scalar secret names storage;
/// secret pairs show one `KEY=<hidden>` line per key — the names are the
/// server's, and anything after the `=` is masked here no matter what the
/// server sent, so a value can never leak through the display.
pub fn display_field(field: &ListFieldValue, schema: Option<&ListFieldSchema>) -> String {
    use crate::language::message;
    if let Some(schema) = schema {
        match &schema.kind {
            FieldKind::Secret => return display_secret(&field.value, field.explicit),
            FieldKind::Pairs { secret: true } => {
                return match &field.value {
                    SettingValue::Unset => message("settings.default").into(),
                    SettingValue::Text(text) if text.trim().is_empty() => {
                        message("settings.default").into()
                    }
                    SettingValue::Text(text) => mask_pairs(text),
                    _ => "Saved".into(),
                };
            }
            _ => {}
        }
    }
    if matches!(&field.value, SettingValue::Text(text) if text.is_empty()) {
        return message("settings.default").into();
    }
    display_scalar(&field.value)
}

pub fn display_scalar(value: &SettingValue) -> String {
    use crate::language::message;
    match value {
        SettingValue::Unset => message("settings.default").into(),
        SettingValue::Flag(true) => message("settings.on").into(),
        SettingValue::Flag(false) => message("settings.off").into(),
        _ => value.wire(),
    }
}

fn display_secret(value: &SettingValue, explicit: bool) -> String {
    if *value == SettingValue::Unset && !explicit {
        if crate::language::spanish() {
            crate::language::message("settings.noKey").into()
        } else {
            "Not set".into()
        }
    } else {
        crate::language::message("settings.keySaved").into()
    }
}

/// One `KEY=<hidden>` line per key, whatever the value held.
pub fn mask_pairs(text: &str) -> String {
    text.lines()
        .map(|line| match line.split_once('=') {
            Some((key, _)) => format!("{key}=<hidden>"),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Checks typed text the way the server will: an empty string resets to the
/// default. Returns the text to send. The server still validates on the way
/// in; this only catches what is obviously wrong before a round trip.
pub fn normalize_setting_value(kind: &SettingKind, text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    match kind {
        SettingKind::Enum(choices) => choices
            .iter()
            .any(|choice| choice.value == trimmed)
            .then(|| trimmed.to_string())
            .ok_or_else(|| "Pick one of the offered values.".to_string()),
        SettingKind::Boolean => match trimmed {
            "true" | "false" => Ok(trimmed.into()),
            _ => Err("Use true or false.".into()),
        },
        SettingKind::Integer { min, max, .. } => {
            normalize_number(trimmed, true, Some(*min), Some(*max))
        }
        SettingKind::Secret
        | SettingKind::Text { .. }
        | SettingKind::Catalog { .. }
        | SettingKind::ModelPrices { .. }
        | SettingKind::McpAccess
        | SettingKind::WebOrder { .. }
        | SettingKind::NativeTools { .. }
        | SettingKind::ModelOverrides { .. }
        | SettingKind::Duration(_)
        | SettingKind::Line(_)
        | SettingKind::List(_)
        | SettingKind::Other(_) => Ok(trimmed.into()),
    }
}

fn bound(number: f64) -> String {
    SettingValue::Number(number).wire()
}

fn normalize_number(
    text: &str,
    integer: bool,
    min: Option<f64>,
    max: Option<f64>,
) -> Result<String, String> {
    let value: f64 = text.parse().map_err(|_| "Type a number.".to_string())?;
    if !value.is_finite() {
        return Err("Type a number.".into());
    }
    if integer && value.fract() != 0. {
        return Err("Type a whole number.".into());
    }
    if min.is_some_and(|min| value < min) || max.is_some_and(|max| value > max) {
        return Err(match (min, max) {
            (Some(min), Some(max)) => {
                format!("Type a number from {} to {}.", bound(min), bound(max))
            }
            (Some(min), None) => format!("Type a number of at least {}.", bound(min)),
            (None, Some(max)) => format!("Type a number no greater than {}.", bound(max)),
            (None, None) => unreachable!("checked a bound"),
        });
    }
    Ok(text.into())
}

/// Checks a list field's typed text. Nested lists are edited entry by entry,
/// never as text.
pub fn normalize_field_value(kind: &FieldKind, text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    match kind {
        FieldKind::Enum(choices) => choices
            .iter()
            .any(|choice| choice.value == trimmed)
            .then(|| trimmed.to_string())
            .ok_or_else(|| "Pick one of the offered values.".to_string()),
        FieldKind::Boolean => match trimmed {
            "true" | "false" => Ok(trimmed.into()),
            _ => Err("Use true or false.".into()),
        },
        FieldKind::Integer { min, max } => normalize_number(trimmed, true, *min, *max),
        FieldKind::Number { min, max } => normalize_number(trimmed, false, *min, *max),
        FieldKind::NestedList { .. } | FieldKind::Effort => {
            Err("Change this where its entries are listed.".into())
        }
        FieldKind::Text { .. }
        | FieldKind::Words { .. }
        | FieldKind::Secret
        | FieldKind::Pairs { .. }
        | FieldKind::Other(_) => Ok(trimmed.into()),
    }
}

fn model_json_object(model: &DiscoveredModel, include_id: bool) -> serde_json::Map<String, Value> {
    let mut map = serde_json::Map::new();
    if include_id {
        map.insert("id".into(), Value::String(model.id.clone()));
    }
    if let Some(tokens) = model.context_window {
        map.insert("contextWindow".into(), tokens.into());
    }
    if let Some(tokens) = model.max_output {
        map.insert("maxOutput".into(), tokens.into());
    }
    if let Some(vision) = model.vision {
        map.insert("vision".into(), Value::Bool(vision));
    }
    if let Some(family) = model.family.as_deref().filter(|s| !s.is_empty()) {
        map.insert("family".into(), Value::String(family.into()));
    }
    if !model.efforts.is_empty() {
        map.insert(
            "efforts".into(),
            Value::Array(
                model
                    .efforts
                    .iter()
                    .map(|e| Value::String(e.clone()))
                    .collect(),
            ),
        );
    }
    map
}

/// One discovered model as the JSON `settings.set` takes for
/// `providers.harness.profiles[<id>].models[<modelId>]`.
pub fn model_document(model: &DiscoveredModel) -> String {
    Value::Object(model_json_object(model, false)).to_string()
}

/// The guided "add a Harness provider" flow's document: the JSON
/// `settings.set` takes for a new `providers.harness.profiles[<id>]` entry.
/// Only the key's variable NAME is ever stored here, never a key.
pub fn profile_document(
    base_url: &str,
    api_format: &str,
    key_env: &str,
    models: &[DiscoveredModel],
) -> Result<String, String> {
    profile_document_with_options(base_url, api_format, key_env, None, None, models)
}

/// Full profile document builder supporting optional display name and service tier.
pub fn profile_document_with_options(
    base_url: &str,
    api_format: &str,
    key_env: &str,
    label: Option<&str>,
    service_tier: Option<&str>,
    models: &[DiscoveredModel],
) -> Result<String, String> {
    let base_url = base_url.trim();
    if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
        return Err("Type the server's address, starting with http:// or https://.".into());
    }
    if !["chat", "responses", "anthropic"].contains(&api_format) {
        return Err("Pick the chat, responses or anthropic format.".into());
    }
    if models.is_empty() {
        return Err("Add at least one model.".into());
    }
    let mut document = serde_json::Map::new();
    if let Some(label) = label.map(str::trim).filter(|s| !s.is_empty()) {
        document.insert("label".into(), Value::String(label.into()));
    }
    document.insert("apiFormat".into(), Value::String(api_format.into()));
    document.insert("baseUrl".into(), Value::String(base_url.into()));
    let key_env = key_env.trim();
    if !key_env.is_empty() {
        document.insert("apiKeyEnv".into(), Value::String(key_env.into()));
    }
    if let Some(tier) = service_tier.map(str::trim).filter(|s| !s.is_empty()) {
        document.insert("serviceTier".into(), Value::String(tier.into()));
    }
    document.insert(
        "models".into(),
        Value::Array(
            models
                .iter()
                .map(|model| Value::Object(model_json_object(model, true)))
                .collect(),
        ),
    );
    Ok(Value::Object(document).to_string())
}

/// An MCP server from one line: an http(s) address, or a command with its
/// arguments. Secrets are added field by field afterwards, never here.
pub fn mcp_document(target: &str) -> Result<String, String> {
    let text = target.trim();
    if text.is_empty() {
        return Err("Type an address or a command.".into());
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        let mut document = serde_json::Map::new();
        document.insert("type".into(), Value::String("http".into()));
        document.insert("url".into(), Value::String(text.into()));
        return Ok(Value::Object(document).to_string());
    }
    let mut words = text.split_whitespace();
    let command = words.next().unwrap_or_default();
    if command.is_empty() {
        return Err("Type an address or a command.".into());
    }
    let mut document = serde_json::Map::new();
    document.insert("type".into(), Value::String("stdio".into()));
    document.insert("command".into(), Value::String(command.into()));
    let args: Vec<Value> = words.map(|word| Value::String(word.into())).collect();
    if !args.is_empty() {
        document.insert("args".into(), Value::Array(args));
    }
    Ok(Value::Object(document).to_string())
}

pub fn acp_agent_document(target: &str) -> Result<String, String> {
    let text = target.trim();
    let mut words = text.split_whitespace();
    let command = words.next().unwrap_or_default();
    if command.is_empty() {
        return Err("Type a command to launch the ACP agent.".into());
    }
    let mut document = serde_json::Map::new();
    document.insert("command".into(), Value::String(command.into()));
    let args: Vec<Value> = words.map(|word| Value::String(word.into())).collect();
    if !args.is_empty() {
        document.insert("args".into(), Value::Array(args));
    }
    document.insert("enabled".into(), Value::Bool(true));
    Ok(Value::Object(document).to_string())
}

#[derive(Clone, Debug, PartialEq)]
pub struct AcpRegistryPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub available: bool,
    pub note: Option<String>,
}

impl AcpRegistryPreset {
    pub fn from_json(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str()?.trim();
        let name = value.get("name")?.as_str()?.trim();
        if id.is_empty() || name.is_empty() {
            return None;
        }
        let env = value
            .get("env")
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            id: id.to_string(),
            name: name.to_string(),
            description: value
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            version: value
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_string),
            command: value
                .get("command")
                .and_then(Value::as_str)
                .map(str::to_string),
            args: value
                .get("args")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            env,
            available: value
                .get("available")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            note: value
                .get("note")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    pub fn command_line(&self) -> String {
        let Some(command) = self.command.as_deref() else {
            return String::new();
        };
        if self.args.is_empty() {
            command.to_string()
        } else {
            format!("{command} {}", self.args.join(" "))
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AcpRegistryCatalog {
    pub agents: Vec<AcpRegistryPreset>,
    pub source: String,
}

impl AcpRegistryCatalog {
    pub fn from_json(value: &Value) -> Option<Self> {
        let agents = value
            .get("agents")?
            .as_array()?
            .iter()
            .filter_map(AcpRegistryPreset::from_json)
            .collect();
        let source = value
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("cache")
            .to_string();
        Some(Self { agents, source })
    }
}

pub fn acp_agent_document_from_preset(preset: &AcpRegistryPreset) -> Result<String, String> {
    let command = preset
        .command
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "This registry entry has no launch command for this platform.".to_string()
        })?;
    let mut document = serde_json::Map::new();
    document.insert("name".into(), Value::String(preset.name.clone()));
    document.insert("command".into(), Value::String(command.into()));
    if !preset.args.is_empty() {
        document.insert(
            "args".into(),
            Value::Array(preset.args.iter().cloned().map(Value::String).collect()),
        );
    }
    if !preset.env.is_empty() {
        let mut env = serde_json::Map::new();
        for (k, v) in &preset.env {
            env.insert(k.clone(), Value::String(v.clone()));
        }
        document.insert("env".into(), Value::Object(env));
    }
    document.insert("enabled".into(), Value::Bool(true));
    Ok(Value::Object(document).to_string())
}

/// A line the settings window shows after an export or import.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsNotice {
    pub text: String,
    pub error: bool,
}

/// A memory as the save form holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryDraft {
    pub name: String,
    pub description: String,
    pub memory_type: String,
    pub body: String,
    pub scope: String,
}

/// A harness test or probe, while it runs and after.
#[derive(Clone, Debug, PartialEq)]
pub enum HarnessRun {
    Running {
        scope: String,
        kind: String,
        name: String,
    },
    Done {
        scope: String,
        kind: String,
        name: String,
        ok: bool,
        message: String,
        tools: Vec<String>,
    },
    Failed {
        scope: String,
        kind: String,
        name: String,
        message: String,
    },
}

impl HarnessRun {
    pub fn running(scope: &str, kind: &str, name: &str) -> Self {
        Self::Running {
            scope: scope.into(),
            kind: kind.into(),
            name: name.into(),
        }
    }

    pub fn failed(scope: &str, kind: &str, name: &str, message: String) -> Self {
        Self::Failed {
            scope: scope.into(),
            kind: kind.into(),
            name: name.into(),
            message,
        }
    }

    pub fn matches(&self, scope: &str, name: &str) -> bool {
        match self {
            Self::Running {
                scope: at,
                name: of,
                ..
            }
            | Self::Done {
                scope: at,
                name: of,
                ..
            }
            | Self::Failed {
                scope: at,
                name: of,
                ..
            } => at == scope && of == name,
        }
    }

    /// Reads a `harness.profile.test` / `mcp.server.test` answer.
    pub fn test_done(scope: &str, kind: &str, name: &str, result: &Value) -> Self {
        let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
        Self::Done {
            scope: scope.into(),
            kind: kind.into(),
            name: name.into(),
            ok,
            message: text(result, "message").unwrap_or_default(),
            tools: result
                .get("tools")
                .and_then(Value::as_array)
                .map(|tools| {
                    tools
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// Reads a `harness.profile.probe` answer: the battery's own summary.
    pub fn probe_done(profile: &str, result: &Value) -> Self {
        let stopped = text(result, "stopped");
        let notes: Vec<String> = result
            .get("notes")
            .and_then(Value::as_array)
            .map(|notes| {
                notes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let checks = result
            .get("checks")
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0);
        let message = match (&stopped, notes.is_empty()) {
            (Some(reason), _) => format!("Stopped early: {reason}"),
            (None, false) => notes.join("; "),
            (None, true) => format!("{checks} checks ran."),
        };
        Self::Done {
            scope: "harness".into(),
            kind: "probe".into(),
            name: profile.into(),
            ok: stopped.is_none(),
            message,
            tools: vec![],
        }
    }
}

/// Parameters for `harness.models.discover`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoverRequest {
    pub base_url: String,
    pub api_format: String,
    pub api_key_env: Option<String>,
    pub api_key: Option<String>,
    pub profile_id: Option<String>,
}

/// A model id and the capabilities advertised by its server or catalog, if known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscoveredModel {
    pub id: String,
    pub context_window: Option<u64>,
    pub max_output: Option<u64>,
    pub vision: Option<bool>,
    pub family: Option<String>,
    pub efforts: Vec<String>,
}

impl DiscoveredModel {
    pub fn bare(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }
}

/// Whether a model id carries a regional Bedrock CRIS prefix (`us.`, `eu.`, `ap.`, …).
pub fn is_cris_regional(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    ["us-gov.", "us.", "eu.", "apac.", "ap.", "in.", "jp.", "au."]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Whether a model list mixes Global CRIS (`global.*`) and regional CRIS profiles.
pub fn has_cris_profiles(models: &[DiscoveredModel]) -> bool {
    models
        .iter()
        .any(|m| m.id.to_ascii_lowercase().starts_with("global."))
        && models.iter().any(|m| is_cris_regional(&m.id))
}

/// Filters discovered models by search words. When `query` is empty and
/// `show_all_regions` is false on a mixed CRIS list, defaults to Global CRIS
/// profiles while allowing any typed query to search regional profiles too.
pub fn filter_discovered_models<'a>(
    models: &'a [DiscoveredModel],
    query: &str,
    show_all_regions: bool,
) -> Vec<&'a DiscoveredModel> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        if !show_all_regions && has_cris_profiles(models) {
            return models.iter().filter(|m| !is_cris_regional(&m.id)).collect();
        }
        return models.iter().collect();
    }
    models
        .iter()
        .filter(|m| {
            let lower = m.id.to_ascii_lowercase();
            words.iter().all(|w| lower.contains(w))
        })
        .collect()
}

/// A model discovery answer: the host's models, or why it failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovery {
    pub host: Option<String>,
    pub models: Vec<DiscoveredModel>,
    pub error: Option<String>,
}

impl Discovery {
    pub fn from_json(result: &Value) -> Self {
        if result.get("ok").and_then(Value::as_bool).unwrap_or(false) {
            Self {
                host: text(result, "host"),
                models: result
                    .get("models")
                    .and_then(Value::as_array)
                    .map(|models| {
                        models
                            .iter()
                            .filter_map(|model| {
                                Some(DiscoveredModel {
                                    id: text(model, "id")?,
                                    context_window: model
                                        .get("contextWindow")
                                        .and_then(Value::as_u64),
                                    max_output: model.get("maxOutput").and_then(Value::as_u64),
                                    vision: model.get("vision").and_then(Value::as_bool),
                                    family: text(model, "family"),
                                    efforts: model
                                        .get("efforts")
                                        .and_then(Value::as_array)
                                        .map(|items| {
                                            items
                                                .iter()
                                                .filter_map(Value::as_str)
                                                .map(str::to_string)
                                                .collect()
                                        })
                                        .unwrap_or_default(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                error: None,
            }
        } else {
            Self {
                host: text(result, "host"),
                models: vec![],
                error: Some(text(result, "message").unwrap_or_else(|| "Discovery failed.".into())),
            }
        }
    }
}

/// One memory, with its body once read.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryEntry {
    pub name: String,
    pub description: String,
    pub memory_type: String,
    pub scope: String,
    pub body: Option<String>,
}

impl MemoryEntry {
    pub fn from_json(memory: &Value) -> Option<Self> {
        Some(Self {
            name: text(memory, "name")?,
            description: text(memory, "description").unwrap_or_default(),
            memory_type: text(memory, "type").unwrap_or_else(|| "reference".into()),
            scope: text(memory, "scope").unwrap_or_else(|| "global".into()),
            body: text(memory, "body"),
        })
    }
}

/// What `memory.list` answers with: every memory a thread sees, global first.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryList {
    pub project_id: Option<String>,
    pub memories: Vec<MemoryEntry>,
}

impl MemoryList {
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            project_id: text(value, "projectId"),
            memories: value
                .get("memories")
                .and_then(Value::as_array)
                .map(|memories| memories.iter().filter_map(MemoryEntry::from_json).collect())
                .unwrap_or_default(),
        })
    }
}

/// Keyword matches with excerpts.
#[derive(Clone, Debug, PartialEq)]
pub struct MemorySearch {
    pub total: usize,
    pub matches: Vec<MemoryMatch>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryMatch {
    pub name: String,
    pub description: String,
    pub scope: String,
    pub excerpt: String,
}

impl MemorySearch {
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            total: value.get("total").and_then(Value::as_u64).unwrap_or(0) as usize,
            matches: value
                .get("memories")
                .and_then(Value::as_array)
                .map(|memories| {
                    memories
                        .iter()
                        .filter_map(|memory| {
                            Some(MemoryMatch {
                                name: text(memory, "name")?,
                                description: text(memory, "description").unwrap_or_default(),
                                scope: text(memory, "scope").unwrap_or_default(),
                                excerpt: text(memory, "excerpt").unwrap_or_default(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// The embeddings engine behind semantic memory search.
#[derive(Clone, Debug, PartialEq)]
pub struct Embeddings {
    pub state: String,
    pub phase: String,
    pub message: Option<String>,
    pub percent: Option<f64>,
    pub busy: bool,
    pub indexed: usize,
}

impl Embeddings {
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            state: text(value, "state").unwrap_or_else(|| "stopped".into()),
            phase: text(value, "phase").unwrap_or_else(|| "idle".into()),
            message: text(value, "message"),
            percent: number(value, "percent"),
            busy: boolean(value, "busy").unwrap_or(false),
            indexed: value.get("indexed").and_then(Value::as_u64).unwrap_or(0) as usize,
        })
    }

    pub fn line(&self) -> String {
        match self.state.as_str() {
            "ready" => format!("Ready · {} memories indexed", self.indexed),
            "loading" => match self.percent {
                Some(percent) => format!("Loading · {}%", percent.round()),
                None => "Loading…".into(),
            },
            "failed" => format!(
                "Stopped · {}",
                self.message.as_deref().unwrap_or("the engine failed")
            ),
            _ => self.message.clone().unwrap_or_else(|| "Off".into()),
        }
    }
}

/// A skill the manager lists.
#[derive(Clone, Debug, PartialEq)]
pub struct ManagedSkill {
    pub source: String,
    pub folder: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub enabled: bool,
    pub editable: bool,
    pub providers: Vec<String>,
}

impl ManagedSkill {
    pub fn from_json(skill: &Value) -> Option<Self> {
        Some(Self {
            source: text(skill, "source")?,
            folder: text(skill, "folder")?,
            name: text(skill, "name").unwrap_or_default(),
            description: text(skill, "description").unwrap_or_default(),
            path: text(skill, "path").unwrap_or_default(),
            enabled: boolean(skill, "enabled").unwrap_or(true),
            editable: boolean(skill, "editable").unwrap_or(false),
            providers: skill
                .get("providers")
                .and_then(Value::as_array)
                .map(|providers| {
                    providers
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    pub fn provider_on(&self, id: &str) -> bool {
        self.providers.is_empty() || self.providers.iter().any(|provider| provider == id)
    }

    /// Empty is the wire representation of all providers, never of none.
    pub fn toggle_provider(&self, id: &str) -> Option<Vec<String>> {
        let on: Vec<String> = SKILL_PROVIDERS
            .iter()
            .map(|(provider, _)| *provider)
            .filter(|provider| self.provider_on(provider) != (*provider == id))
            .map(str::to_string)
            .collect();
        if on.is_empty() {
            None
        } else if on.len() == SKILL_PROVIDERS.len() {
            Some(vec![])
        } else {
            Some(on)
        }
    }
}

/// A provider a skill can be limited to, in the manager's own words.
pub const SKILL_PROVIDERS: [(&str, &str); 4] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("opencode", "OpenCode"),
    ("harness", "Moxen Harness"),
];

/// One device paired for remote access.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    pub connections: usize,
}

impl RemoteDevice {
    fn from_json(device: &Value) -> Option<Self> {
        Some(Self {
            id: text(device, "id")?,
            name: text(device, "name").unwrap_or_default(),
            connections: device
                .get("connections")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
        })
    }
}

/// An open pairing: the code the other machine types.
#[derive(Clone, Debug, PartialEq)]
pub struct Pairing {
    pub code: String,
    pub addresses: Vec<String>,
}

impl Pairing {
    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            code: text(value, "code")?,
            addresses: value
                .get("addresses")
                .and_then(Value::as_array)
                .map(|addresses| {
                    addresses
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// Remote access as the server sees it, with the paired devices.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteState {
    pub available: bool,
    pub enabled: bool,
    pub listening: Vec<String>,
    pub error: Option<String>,
    pub devices: Vec<RemoteDevice>,
    pub pairing: Option<Pairing>,
}

impl RemoteState {
    pub fn status_from_json(value: &Value) -> Option<Self> {
        let listening: Vec<String> = value
            .get("listening")
            .and_then(Value::as_array)
            .map(|addresses| {
                addresses
                    .iter()
                    .filter_map(|address| {
                        let host = text(address, "host")?;
                        let port = address.get("port").and_then(Value::as_u64)?;
                        Some(format!("{host}:{port}"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            available: boolean(value, "available").unwrap_or(true),
            enabled: boolean(value, "enabled").unwrap_or(false),
            listening,
            error: text(value, "error"),
            devices: vec![],
            pairing: None,
        })
    }

    pub fn with_devices(mut self, value: &Value) -> Self {
        self.devices = value
            .get("devices")
            .and_then(Value::as_array)
            .map(|devices| devices.iter().filter_map(RemoteDevice::from_json).collect())
            .unwrap_or_default();
        self
    }

    /// One line on what is listening, in the TUI's words.
    pub fn line(&self) -> String {
        if !self.available {
            return "Unavailable on this server.".into();
        }
        if !self.enabled {
            return "Off.".into();
        }
        if self.listening.is_empty() {
            return self
                .error
                .clone()
                .unwrap_or_else(|| "On, but nothing is listening.".into());
        }
        format!("Listening on {}.", self.listening.join(", "))
    }
}

/// A provider updater's newest version, and Moxen's own update check.
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateState {
    pub providers: Vec<ProviderLatest>,
    pub check_enabled: bool,
    /// Moxen's own status: up-to-date, available, no-release, unavailable.
    pub status: Option<String>,
    pub current: Option<String>,
    pub latest: Option<String>,
    pub reason: Option<String>,
    pub updatable: bool,
    pub install_kind: Option<String>,
    pub release_notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderLatest {
    pub id: String,
    pub latest: Option<String>,
}

/// Live status of one provider client during or after `provider.update` / `provider.update-all`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderUpdateItemStatus {
    Updating,
    Updated {
        before: Option<String>,
        after: Option<String>,
    },
    UpToDate {
        version: Option<String>,
    },
    Failed {
        error: String,
    },
}

/// Live progress and outcome of the most recent provider update run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderUpdateRun {
    pub running: bool,
    pub items: Vec<(String, ProviderUpdateItemStatus)>,
    pub summary: Option<String>,
    pub had_error: bool,
}

impl ProviderUpdateRun {
    pub fn from_update_all_json(value: &Value, fallback_targets: &[String]) -> Self {
        let mut items = Vec::new();
        let mut had_error = false;
        if let Some(results) = value.get("results").and_then(Value::as_array) {
            for entry in results {
                let Some(provider) = text(entry, "provider") else {
                    continue;
                };
                if boolean(entry, "ok").unwrap_or(false) {
                    let update = entry.get("update");
                    let updated = update.and_then(|u| boolean(u, "updated")).unwrap_or(false);
                    let before = update.and_then(|u| text(u, "before"));
                    let after = update.and_then(|u| text(u, "after"));
                    let status = if updated {
                        ProviderUpdateItemStatus::Updated { before, after }
                    } else {
                        ProviderUpdateItemStatus::UpToDate {
                            version: after.or(before),
                        }
                    };
                    items.push((provider, status));
                } else {
                    had_error = true;
                    let error = text(entry, "error").unwrap_or_else(|| "Update failed".into());
                    items.push((provider, ProviderUpdateItemStatus::Failed { error }));
                }
            }
        }
        if items.is_empty() {
            for id in fallback_targets {
                items.push((
                    id.clone(),
                    ProviderUpdateItemStatus::UpToDate { version: None },
                ));
            }
        }
        Self {
            running: false,
            items,
            summary: Some(provider_update_all_line(value)),
            had_error,
        }
    }
}

impl UpdateState {
    pub fn providers_from_json(value: &Value) -> Vec<ProviderLatest> {
        ["claude", "opencode", "codex", "antigravity", "vibe"]
            .iter()
            .filter_map(|id| {
                let entry = value.get(id)?;
                if entry.is_null() {
                    return None;
                }
                Some(ProviderLatest {
                    id: id.to_string(),
                    latest: text(entry, "latest"),
                })
            })
            .collect()
    }

    pub fn check_from_json(value: &Value) -> Option<Self> {
        let install = value.get("install")?;
        Some(Self {
            providers: vec![],
            check_enabled: true,
            status: text(value, "status"),
            current: text(install, "version").or_else(|| text(value, "version")),
            latest: value
                .get("latest")
                .and_then(|latest| text(latest, "version")),
            reason: text(value, "reason"),
            updatable: boolean(value, "updatable").unwrap_or(false),
            install_kind: text(install, "kind"),
            release_notes: value
                .get("latest")
                .and_then(|release| text(release, "notes")),
        })
    }

    /// Moxen's own update in one line.
    pub fn line(&self) -> String {
        match self.status.as_deref() {
            Some("up-to-date") => "Moxen is up to date.".into(),
            Some("available") => match (&self.current, &self.latest) {
                (Some(current), Some(latest)) => format!("{current} → {latest} ready."),
                _ => "An update is ready.".into(),
            },
            Some("no-release") => "No release published.".into(),
            _ => self
                .reason
                .clone()
                .unwrap_or_else(|| "Could not check.".into()),
        }
    }
}

/// Public, credential-free summary of one configured provider account (`providers.accounts`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderAccountSummary {
    pub kind: String,
    pub id: String,
    pub instance_id: String,
    pub label: String,
    pub enabled: bool,
    pub home_path: Option<String>,
    pub binary_path: Option<String>,
    pub launch_args: Option<String>,
    pub env: BTreeMap<String, String>,
    pub model: Option<String>,
    pub thinking_effort: Option<String>,
    pub email: Option<String>,
    pub workspace_name: Option<String>,
    pub plan_type: Option<String>,
    pub signed_in: Option<bool>,
    pub codex_home_path: Option<String>,
    pub codex_binary_path: Option<String>,
    pub codex_launch_args: Option<String>,
    pub codex_verified: bool,
    /// Why a configured account cannot run regardless of its `enabled` flag:
    /// an extra or isolated Antigravity account.
    pub disabled_reason: Option<String>,
}

impl ProviderAccountSummary {
    pub fn from_json(value: &Value) -> Option<Self> {
        let kind = text(value, "kind")?;
        let id = text(value, "id")?;
        let instance_id = text(value, "instanceId").unwrap_or_else(|| format!("{kind}/{id}"));
        let label = text(value, "label").unwrap_or_else(|| id.clone());
        let env = value
            .get("env")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            kind,
            id,
            instance_id,
            label,
            enabled: boolean(value, "enabled").unwrap_or(true),
            home_path: text(value, "homePath"),
            binary_path: text(value, "binaryPath"),
            launch_args: text(value, "launchArgs"),
            env,
            model: text(value, "model"),
            thinking_effort: text(value, "thinkingEffort"),
            email: text(value, "email"),
            workspace_name: text(value, "workspaceName"),
            plan_type: text(value, "planType"),
            signed_in: boolean(value, "signedIn"),
            codex_home_path: text(value, "codexHomePath"),
            codex_binary_path: text(value, "codexBinaryPath"),
            codex_launch_args: text(value, "codexLaunchArgs"),
            codex_verified: boolean(value, "codexVerified").unwrap_or(false),
            disabled_reason: text(value, "disabledReason"),
        })
    }

    pub fn list_from_json(value: &Value) -> Vec<Self> {
        value
            .get("accounts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Self::from_json)
            .collect()
    }
}

/// Summarize the answer from `provider.update-all` into a single notice line.
pub fn provider_update_all_line(result: &Value) -> String {
    let Some(items) = result.get("results").and_then(Value::as_array) else {
        return "Providers updated.".into();
    };
    let mut parts = Vec::new();
    for item in items {
        let provider = text(item, "provider").unwrap_or_default();
        let ok = boolean(item, "ok").unwrap_or(false);
        if ok {
            let line = item
                .get("update")
                .map(provider_update_line)
                .unwrap_or_else(|| "Updated.".into());
            parts.push(format!("{provider}: {line}"));
        } else {
            let err = text(item, "error").unwrap_or_else(|| "failed".into());
            parts.push(format!("{provider}: {err}"));
        }
    }
    if parts.is_empty() {
        "No providers updated.".into()
    } else {
        parts.join(" · ")
    }
}

/// What a provider updater run reports.
pub fn provider_update_line(result: &Value) -> String {
    let after = text(result, "after");
    let updated = result
        .get("updated")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if updated {
        return match after {
            Some(version) => format!("Updated to {version}."),
            None => "Updated.".into(),
        };
    }
    let output = text(result, "output").unwrap_or_default();
    let first = output.lines().next().unwrap_or_default().trim();
    if first.is_empty() {
        "Already current.".into()
    } else {
        first.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DiscoveredModel, Discovery, Embeddings, FieldKind, HarnessRun, ListFieldValue, MemoryList,
        MemorySearch, ProviderAccountSummary, RemoteState, SettingKind, SettingValue, Snapshot,
        UpdateState, display_field, display_value, filter_discovered_models, has_cris_profiles,
        mcp_document, model_document, normalize_field_value, normalize_setting_value,
        profile_document, profile_document_with_options, provider_update_all_line,
        provider_update_line, section_label, section_order,
    };
    use serde_json::{Value, json};

    #[test]
    fn decodes_provider_account_summaries_and_update_all_lines() {
        let accounts = ProviderAccountSummary::list_from_json(&json!({
            "accounts": [
                {
                    "kind": "claude",
                    "id": "work",
                    "instanceId": "claude/work",
                    "label": "Work",
                    "enabled": true,
                    "homePath": "~/.claude-work",
                    "env": { "FOO": "1" }
                },
                {
                    "kind": "chatgpt",
                    "id": "personal",
                    "instanceId": "chatgpt/personal",
                    "label": "Personal",
                    "enabled": false,
                    "email": "u@example.test",
                    "planType": "plus",
                    "signedIn": true,
                    "codexVerified": true
                }
            ]
        }));
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].instance_id, "claude/work");
        assert_eq!(accounts[0].env.get("FOO").map(String::as_str), Some("1"));
        assert_eq!(accounts[1].email.as_deref(), Some("u@example.test"));
        assert!(accounts[1].codex_verified);

        let line = provider_update_all_line(&json!({
            "results": [
                { "provider": "claude", "ok": true, "update": { "updated": true, "after": "2.2.0" } },
                { "provider": "opencode", "ok": false, "error": "offline" }
            ]
        }));
        assert!(line.contains("claude: Updated to 2.2.0."));
        assert!(line.contains("opencode: offline"));
    }

    fn snapshot() -> Snapshot {
        Snapshot::from_json(&json!({
            "path": "/home/u/.moxen/config.json", "exists": true,
            "settings": [
                {"descriptor": {"key": "ui.theme", "label": "Theme", "description": "The look.",
                    "section": "interface", "group": "Looks", "kind": {"type": "enum", "choices": [
                        {"value": "auto", "label": "Auto"}, {"value": "dark", "label": "Dark"}]}},
                 "value": "dark", "explicit": true,
                 "effective": {"value": "dark", "label": "Dark"}},
                {"descriptor": {"key": "ui.usageRefreshSeconds", "label": "Refresh", "description": "How often.",
                    "section": "interface", "kind": {"type": "integer", "min": 5, "max": 600, "unit": "s"}},
                 "value": 30, "explicit": false},
                {"descriptor": {"key": "providers.harness.apiKey", "label": "Key", "description": "A key.",
                    "section": "provider:harness", "kind": {"type": "secret"}},
                 "value": "keychain:providers.harness.apiKey", "explicit": true},
                {"descriptor": {"key": "providers.harness.apiKey", "label": "Missing", "description": "A key.",
                    "section": "provider:harness", "kind": {"type": "secret"}},
                 "value": "", "explicit": false},
                {"descriptor": {"key": "mcpServers", "label": "Servers", "description": "Servers.",
                    "section": "mcp", "kind": {"type": "list", "noun": "server",
                    "actions": ["test", "duplicate"], "fields": [
                        {"path": "url", "label": "Address", "description": "Where.", "group": "Connect", "kind": {"type": "string"}},
                        {"path": "env", "label": "Secrets", "description": "Keys.", "group": "Connect",
                         "kind": {"type": "pairs", "secret": true}}]}},
                 "value": "", "explicit": false,
                 "items": [{"id": "search", "title": "search", "summary": "http · https://x",
                    "status": null,
                    "fields": [{"path": "url", "value": "https://x", "explicit": true},
                               {"path": "env", "value": "TOKEN=<hidden>", "explicit": true}],
                    "resolved": [{"label": "Claude Code", "value": "Gets it", "origin": "the tab"}]}]},
            ],
        }))
        .expect("fixture snapshot")
    }

    #[test]
    fn sections_follow_the_server_tables_order() {
        assert_eq!(section_label("provider:harness"), "Moxen Harness");
        assert_eq!(section_label("mcp"), "MCP servers");
        assert_eq!(section_label("skills"), "Skills");
        assert!(section_order("general") < section_order("provider:harness"));
        assert!(section_order("provider:harness") < section_order("mcp"));
        assert!(section_order("mcp") < section_order("skills"));
        // Unknown sections render after the known ones, never vanish.
        assert_eq!(section_label("next-thing"), "next-thing");
        assert!(section_order("next-thing") >= 14);
        let snapshot = snapshot();
        assert_eq!(
            snapshot.sections(),
            vec!["interface", "provider:harness", "mcp", "skills"]
        );
        assert_eq!(snapshot.find("ui.theme").expect("theme").label, "Theme");
    }

    #[test]
    fn secret_values_are_named_never_shown() {
        let snapshot = snapshot();
        let stored = snapshot.find("providers.harness.apiKey").expect("key");
        assert_eq!(display_value(stored), "Saved in the keychain");
        let missing = snapshot
            .settings
            .iter()
            .find(|view| view.label == "Missing")
            .expect("missing");
        assert_eq!(display_value(missing), "Not set");
        // The keychain reference itself is never drawn, only the fact one exists.
        assert!(!display_value(stored).contains("providers.harness"));
        let servers = snapshot.find("mcpServers").expect("servers");
        let item = &servers.items[0];
        let env = item
            .fields
            .iter()
            .find(|field| field.path == "env")
            .expect("env");
        let schema = servers.field_schema("env").expect("schema");
        // A secret pair line passes through opaquely: the name, never a value.
        assert_eq!(display_field(env, Some(schema)), "TOKEN=<hidden>");
        // Even a value that arrived in the clear draws masked.
        let hostile = ListFieldValue {
            path: "env".into(),
            value: SettingValue::Text("TOKEN=real-secret".into()),
            explicit: true,
            effective: None,
            choices: vec![],
            items: vec![],
        };
        assert_eq!(
            display_field(&hostile, servers.field_schema("env")),
            "TOKEN=<hidden>"
        );
        let url = item
            .fields
            .iter()
            .find(|field| field.path == "url")
            .expect("url");
        assert_eq!(display_field(url, servers.field_schema("url")), "https://x");
    }

    #[test]
    fn setting_values_validate_like_the_server_will() {
        let kind = SettingKind::Enum(vec![]);
        assert!(normalize_setting_value(&kind, "").is_ok());
        let kind = SettingKind::Integer {
            min: 5.,
            max: 600.,
            unit: None,
            binary: false,
        };
        assert_eq!(
            normalize_setting_value(&kind, "30").expect("in range"),
            "30"
        );
        assert_eq!(normalize_setting_value(&kind, "").expect("reset"), "");
        assert!(normalize_setting_value(&kind, "many").is_err());
        assert!(normalize_setting_value(&kind, "4").is_err());
        assert!(normalize_setting_value(&kind, "601").is_err());
        let kind = SettingKind::Boolean;
        assert!(normalize_setting_value(&kind, "true").is_ok());
        assert!(normalize_setting_value(&kind, "yes").is_err());
        // Nested lists are edited entry by entry, never as text.
        assert!(
            normalize_field_value(
                &FieldKind::NestedList {
                    noun: "model".into(),
                    fields: vec![]
                },
                "x"
            )
            .is_err()
        );
        assert!(
            normalize_field_value(
                &FieldKind::Text {
                    multiline: false,
                    placeholder: None
                },
                " anything "
            )
            .is_ok()
        );
    }

    #[test]
    fn numeric_list_fields_reject_out_of_range_nonfinite_and_fractional_integers() {
        let slots = FieldKind::from_json(&json!({"type":"integer", "min":1}));
        assert_eq!(normalize_field_value(&slots, " 4 ").unwrap(), "4");
        for invalid in ["0", "-1", "1.25", "NaN", "inf"] {
            assert!(normalize_field_value(&slots, invalid).is_err(), "{invalid}");
        }
        let top_p = FieldKind::from_json(&json!({"type":"number", "min":0, "max":1}));
        assert_eq!(normalize_field_value(&top_p, "0.25").unwrap(), "0.25");
        assert_eq!(normalize_field_value(&top_p, " ").unwrap(), "");
        assert!(normalize_field_value(&top_p, "-0.25").is_err());
        assert!(normalize_field_value(&top_p, "1.25").is_err());
    }

    #[test]
    fn skill_provider_toggle_treats_empty_as_all_and_never_sends_none() {
        let mut skill = super::ManagedSkill::from_json(
            &json!({"source":"agents","folder":"review","providers":[]}),
        )
        .unwrap();
        assert!(
            super::SKILL_PROVIDERS
                .iter()
                .all(|(provider, _)| skill.provider_on(provider))
        );
        skill.providers = skill.toggle_provider("codex").unwrap();
        assert_eq!(skill.providers, ["claude", "opencode", "harness"]);
        assert!(!skill.provider_on("codex"));
        assert_eq!(skill.toggle_provider("codex"), Some(vec![]));
        skill.providers = vec!["codex".into()];
        assert!(skill.toggle_provider("codex").is_none());
    }

    #[test]
    fn add_documents_hold_ids_and_names_never_keys() {
        let models = ["large", "small"].map(DiscoveredModel::bare);
        let document = profile_document("https://models.example/v1", "chat", "MODELS_KEY", &models)
            .expect("profile");
        assert_eq!(
            document,
            r#"{"apiFormat":"chat","baseUrl":"https://models.example/v1","apiKeyEnv":"MODELS_KEY","models":[{"id":"large"},{"id":"small"}]}"#
        );
        let rich = profile_document_with_options(
            "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1",
            "responses",
            "",
            Some("AWS Bedrock"),
            Some("flex"),
            &[DiscoveredModel {
                id: "global.moonshotai.kimi-k3.1".into(),
                context_window: Some(1_000_000),
                max_output: Some(131_072),
                vision: Some(true),
                family: None,
                efforts: vec!["low".into(), "high".into()],
            }],
        )
        .expect("rich profile");
        let parsed: Value = serde_json::from_str(&rich).expect("json");
        assert_eq!(parsed["label"], "AWS Bedrock");
        assert_eq!(parsed["serviceTier"], "flex");
        assert_eq!(parsed["models"][0]["contextWindow"], 1_000_000);
        assert_eq!(parsed["models"][0]["vision"], true);
        assert_eq!(parsed["models"][0]["efforts"], json!(["low", "high"]));
        assert_eq!(
            model_document(&DiscoveredModel {
                id: "global.moonshotai.kimi-k3.1".into(),
                context_window: Some(1_000_000),
                max_output: Some(131_072),
                vision: Some(true),
                family: None,
                efforts: vec!["high".into()],
            }),
            r#"{"contextWindow":1000000,"maxOutput":131072,"vision":true,"efforts":["high"]}"#
        );
        assert!(profile_document("models.example/v1", "chat", "", &models).is_err());
        assert!(profile_document("https://x", "soap", "", &models).is_err());
        assert!(profile_document("https://x", "chat", "", &[]).is_err());
        assert_eq!(
            mcp_document("https://mcp.example/sse").expect("http"),
            r#"{"type":"http","url":"https://mcp.example/sse"}"#
        );
        assert_eq!(
            mcp_document("npx -y server args").expect("stdio"),
            r#"{"type":"stdio","command":"npx","args":["-y","server","args"]}"#
        );
        assert!(mcp_document("   ").is_err());

        let cris = [
            "global.moonshotai.kimi-k3.1",
            "global.zai.glm-5.4",
            "us.moonshotai.kimi-k3.1",
            "eu.zai.glm-5.4",
        ]
        .map(DiscoveredModel::bare);
        assert!(has_cris_profiles(&cris));
        let default_ids: Vec<&str> = filter_discovered_models(&cris, "", false)
            .into_iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(
            default_ids,
            vec!["global.moonshotai.kimi-k3.1", "global.zai.glm-5.4"]
        );
        let regional_ids: Vec<&str> = filter_discovered_models(&cris, "us.", false)
            .into_iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(regional_ids, vec!["us.moonshotai.kimi-k3.1"]);
        assert_eq!(filter_discovered_models(&cris, "", true).len(), 4);
    }

    #[test]
    fn harness_runs_summarize_tests_and_probes() {
        let run = HarnessRun::test_done(
            "harness",
            "test",
            "office",
            &json!({"ok": true, "message": "Answered in 1.2s.", "tools": ["read", "bash"]}),
        );
        assert!(matches!(run, HarnessRun::Done { ok: true, .. }));
        assert!(run.matches("harness", "office"));
        assert!(!run.matches("mcp", "office"));
        let probe = HarnessRun::probe_done(
            "office",
            &json!({"stopped": null, "notes": ["Single slot."], "checks": []}),
        );
        assert!(matches!(probe, HarnessRun::Done { ok: true, .. }));
        let halted =
            HarnessRun::probe_done("office", &json!({"stopped": "No route.", "notes": []}));
        assert!(matches!(halted, HarnessRun::Done { ok: false, .. }));
    }

    #[test]
    fn memory_and_embeddings_decode() {
        let list = MemoryList::from_json(&json!({
            "projectId": "p", "memories": [
                {"name": "tastes", "description": "Likes.", "type": "user", "scope": "global", "body": "Tea."}],
        }))
        .expect("list");
        assert_eq!(list.memories[0].name, "tastes");
        assert_eq!(list.memories[0].body.as_deref(), Some("Tea."));
        let search = MemorySearch::from_json(&json!({
            "total": 1, "memories": [
                {"name": "tastes", "description": "Likes.", "scope": "global", "excerpt": "…Tea…"}],
        }))
        .expect("search");
        assert_eq!(search.total, 1);
        assert_eq!(search.matches[0].excerpt, "…Tea…");
        let embeddings =
            Embeddings::from_json(&json!({"state": "ready", "busy": false, "indexed": 12}))
                .expect("embeddings");
        assert_eq!(embeddings.line(), "Ready · 12 memories indexed");
        let loading =
            Embeddings::from_json(&json!({"state": "loading", "busy": true, "indexed": 0}))
                .expect("loading");
        assert_eq!(loading.line(), "Loading…");
    }

    #[test]
    fn remote_and_update_states_read_in_plain_words() {
        let remote = RemoteState::status_from_json(&json!({
            "available": true, "enabled": true,
            "listening": [{"host": "192.168.1.2", "port": 47317}],
        }))
        .expect("status")
        .with_devices(&json!({"devices": [{"id": "d1", "name": "Laptop", "connections": 1}]}));
        assert_eq!(remote.line(), "Listening on 192.168.1.2:47317.");
        assert_eq!(remote.devices[0].name, "Laptop");
        let off = RemoteState::status_from_json(&json!({"available": true, "enabled": false}))
            .expect("off");
        assert_eq!(off.line(), "Off.");
        let check = UpdateState::check_from_json(&json!({
            "install": {"version": "0.2.0"}, "status": "available",
            "latest": {"version": "0.3.0"}, "updatable": true,
        }))
        .expect("check");
        assert_eq!(check.line(), "0.2.0 → 0.3.0 ready.");
        assert_eq!(
            UpdateState::providers_from_json(&json!({"claude": {"latest": "2.0.0"}, "codex": {}}))
                [0]
            .latest
            .as_deref(),
            Some("2.0.0")
        );
        assert_eq!(
            provider_update_line(&json!({"updated": true, "after": "2.0.0", "output": ""})),
            "Updated to 2.0.0."
        );
        assert_eq!(
            provider_update_line(&json!({"updated": false, "output": "already current\n"})),
            "already current"
        );
    }

    #[test]
    fn discovery_lists_models_or_says_why_not() {
        let found = Discovery::from_json(&json!({
            "ok": true, "host": "models.example",
            "models": [{"id": "large"}, {"id": "small"}],
        }));
        assert_eq!(
            found
                .models
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            ["large", "small"]
        );
        let failed =
            Discovery::from_json(&json!({"ok": false, "host": null, "message": "No route."}));
        assert_eq!(failed.error.as_deref(), Some("No route."));
        assert!(found.error.is_none());
    }

    #[test]
    fn setting_value_wires_back_to_text() {
        assert_eq!(SettingValue::Text("dark".into()).wire(), "dark");
        assert_eq!(SettingValue::Flag(true).wire(), "true");
        assert_eq!(SettingValue::Number(30.).wire(), "30");
        assert_eq!(SettingValue::Unset.wire(), "");
        assert_eq!(SettingValue::from_json(&json!("")), SettingValue::Unset);
        assert_eq!(SettingValue::from_json(&json!(null)), SettingValue::Unset);
        let field = ListFieldValue::from_json(&json!({"path": "x"})).expect("field");
        assert_eq!(field.value, SettingValue::Unset);
    }

    #[test]
    fn model_prices_parse_update_and_combine_shipped_with_custom() {
        assert_eq!(
            super::with_model_price("a=1, b=2", "b", Some(3.5)),
            "a=1, b=3.5"
        );
        assert_eq!(super::with_model_price("a=1, b=2", "a", None), "b=2");
        assert_eq!(super::parse_usd_input("").unwrap(), None);
        assert_eq!(super::parse_usd_input("$2.5").unwrap(), Some(2.5));
        assert_eq!(super::parse_usd_input("0").unwrap(), Some(0.));
        assert!(super::parse_usd_input("-1").is_err());
        assert!(super::parse_usd_input("nope").is_err());

        let snapshot = Snapshot::from_json(&json!({
            "path": "/config.json",
            "exists": true,
            "settings": [
                {
                    "descriptor": {
                        "key": "providers.claude.modelInputPrices",
                        "label": "Prices per model",
                        "description": "Prices",
                        "section": "provider:claude",
                        "group": "Model prices",
                        "kind": {"type": "string", "multiline": true, "source": "model-prices", "providerKind": "claude"}
                    },
                    "value": "claude-opus-5=6, retired=1",
                    "explicit": true,
                    "shippedPrices": {
                        "claude-opus-5": {"input": 5, "output": 25, "cacheRead": 0.5, "cacheWrite": 6.25}
                    }
                },
                {
                    "descriptor": {
                        "key": "providers.claude.modelOutputPrices",
                        "label": "Output price",
                        "description": "Output",
                        "section": "provider:claude",
                        "group": "Model prices",
                        "hidden": true,
                        "kind": {"type": "string", "multiline": true}
                    },
                    "value": "claude-opus-5=30",
                    "explicit": true
                }
            ]
        }))
        .expect("snapshot");
        let view = snapshot.find("providers.claude.modelInputPrices").unwrap();
        assert_eq!(
            view.kind,
            SettingKind::ModelPrices {
                provider_kind: Some("claude".into())
            }
        );
        assert_eq!(super::custom_price_model_count(view, Some(&snapshot)), 2);
        let entries = super::model_price_entries(view, Some(&snapshot), None, Some("claude"));
        let opus = entries.iter().find(|e| e.slug == "claude-opus-5").unwrap();
        assert_eq!(opus.custom.input, Some(6.));
        assert_eq!(opus.custom.output, Some(30.));
        assert_eq!(opus.shipped.input, Some(5.));
        assert_eq!(opus.shipped.cache_read, Some(0.5));
    }

    #[test]
    fn the_four_structured_sources_decode_with_their_rows() {
        let snapshot = Snapshot::from_json(&json!({
            "path": "/config.json", "exists": true,
            "settings": [
                {"descriptor": {"key": "providers.claude.mcpExclude", "label": "MCP servers",
                    "description": "Servers.", "section": "provider:claude",
                    "kind": {"type": "string", "source": "mcp-server"}},
                 "value": "docs", "explicit": true},
                {"descriptor": {"key": "providers.claude.webSearchOrder", "label": "Search order",
                    "description": "Order.", "section": "provider:claude",
                    "kind": {"type": "string", "source": "web-order", "web": "search"}},
                 "value": "brave, native", "explicit": true,
                 "order": [
                     {"id": "brave", "label": "Brave Search", "summary": "brave_web_search", "locked": null},
                     {"id": "exa", "label": "Exa", "summary": "web_search_exa",
                      "locked": "Exa is not added, or is off for this provider"},
                     {"id": "native", "label": "Claude Code's own", "summary": "WebSearch", "locked": null}]},
                {"descriptor": {"key": "providers.claude.disabledNativeTools", "label": "Built-in tools off",
                    "description": "Tools.", "section": "provider:claude",
                    "kind": {"type": "string", "source": "native-tools", "tools": [
                        {"name": "Bash", "label": "Bash", "group": "Commands", "summary": "Runs shell commands."},
                        {"name": "AskUserQuestion", "label": "Ask a question", "group": "Interaction",
                         "summary": "Asks you multiple-choice questions.",
                         "disabledReason": "No supported removal control."}]}},
                 "value": "", "explicit": false},
                {"descriptor": {"key": "providers.claude.autoHandoffModels", "label": "Per model",
                    "description": "Per model.", "section": "provider:claude",
                    "kind": {"type": "string", "multiline": true, "source": "model-overrides", "providerKind": "claude"}},
                 "value": "claude-opus-5=500000", "explicit": true},
            ],
        }))
        .expect("fixture snapshot");
        assert!(matches!(
            snapshot.find("providers.claude.mcpExclude").unwrap().kind,
            SettingKind::McpAccess
        ));
        let order = snapshot.find("providers.claude.webSearchOrder").unwrap();
        assert!(
            matches!(&order.kind, SettingKind::WebOrder { web } if web.as_deref() == Some("search"))
        );
        assert_eq!(order.order.len(), 3);
        assert_eq!(
            order.order[1].locked.as_deref(),
            Some("Exa is not added, or is off for this provider")
        );
        let tools = snapshot
            .find("providers.claude.disabledNativeTools")
            .unwrap();
        match &tools.kind {
            SettingKind::NativeTools { tools } => {
                assert_eq!(tools.len(), 2);
                assert_eq!(tools[0].name, "Bash");
                assert_eq!(
                    tools[1].disabled_reason.as_deref(),
                    Some("No supported removal control.")
                );
            }
            other => panic!("native tools kind: {other:?}"),
        }
        assert!(
            matches!(&snapshot.find("providers.claude.autoHandoffModels").unwrap().kind,
            SettingKind::ModelOverrides { provider_kind } if provider_kind.as_deref() == Some("claude"))
        );
    }

    #[test]
    fn acp_registry_catalog_decodes_presets_and_builds_agent_documents() {
        let catalog = super::AcpRegistryCatalog::from_json(&json!({
            "source": "network",
            "agents": [
                {
                    "id": "cline",
                    "name": "Cline",
                    "description": "Autonomous agent",
                    "version": "1.2.3",
                    "command": "npx",
                    "args": ["-y", "cline", "--acp"],
                    "env": { "FOO": "bar" },
                    "available": true,
                    "note": null
                },
                {
                    "id": "missing",
                    "name": "Missing",
                    "description": "Not installed",
                    "command": null,
                    "args": [],
                    "available": false,
                    "note": "No compatible build."
                }
            ]
        }))
        .expect("catalog");
        assert_eq!(catalog.source, "network");
        assert_eq!(catalog.agents.len(), 2);
        assert_eq!(catalog.agents[0].command_line(), "npx -y cline --acp");
        let doc: serde_json::Value = serde_json::from_str(
            &super::acp_agent_document_from_preset(&catalog.agents[0]).expect("preset doc"),
        )
        .expect("json");
        assert_eq!(
            doc,
            json!({
                "name": "Cline",
                "command": "npx",
                "args": ["-y", "cline", "--acp"],
                "env": { "FOO": "bar" },
                "enabled": true
            })
        );
        assert!(super::acp_agent_document_from_preset(&catalog.agents[1]).is_err());
    }
}
