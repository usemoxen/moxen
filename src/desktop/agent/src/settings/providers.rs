//! The providers overview and the per-provider pages: accounts with their
//! plan usage, the in-app sign-in and code paste, the ChatGPT/Codex companion
//! pairing, add-account, and the provider update lines.

use std::collections::HashMap;

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{
        ProviderAccountSummary, ProviderUpdateItemStatus, ProviderUpdateRun, Snapshot, UpdateState,
    },
    usage::{format_credits, plan_usage_groups, provider_limits},
};
use moxen_ui::{
    Theme,
    controls::button,
    field, icons,
    tokens::{radius, type_},
};
use rune::{El, TextEdit, col, el, icon, row, text, text_input};

use crate::State;

const ACCOUNT_KINDS: [&str; 3] = ["claude", "chatgpt", "antigravity"];

/// Active step of the v3 3-step Add Account wizard (`B1 → B2 → B3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddStep {
    Details,
    SignIn,
    Done,
}

/// Full-page 3-step Add Account onboarding flow matching `B1/B2/B3-add-account-v3`.
#[derive(Clone)]
pub struct AddWizard {
    pub step: AddStep,
    pub kind: String,
    pub locked: bool,
    pub name: TextEdit,
    pub id: TextEdit,
    /// True once the person edited the ID directly (stops auto-slugging from Name).
    pub id_edited: bool,
    pub error: Option<String>,
    pub suggestion: Option<String>,
    pub started_at: Option<std::time::Instant>,
    pub last_poll: Option<std::time::Instant>,
    pub instance_id: Option<String>,
    /// Account `(kind, slug)` created for an in-flight sign-in; removed
    /// automatically if the user cancels or leaves before sign-in completes.
    pub pending_account: Option<(String, String)>,
}

impl AddWizard {
    pub fn new(kind: String, locked: bool) -> Self {
        Self {
            step: AddStep::Details,
            kind,
            locked,
            name: TextEdit::default(),
            id: TextEdit::default(),
            id_edited: false,
            error: None,
            suggestion: None,
            started_at: None,
            last_poll: None,
            instance_id: None,
            pending_account: None,
        }
    }

    pub fn resolved_slug(&self) -> String {
        let raw = self.id.text.trim();
        if raw.is_empty() {
            slugify_account_id(&self.name.text)
        } else {
            slugify_account_id(raw)
        }
    }

    pub fn resolved_name(&self) -> String {
        let raw = self.name.text.trim();
        if !raw.is_empty() {
            raw.to_string()
        } else {
            self.resolved_slug()
        }
    }
}

pub(crate) fn slugify_account_id(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric() {
            out.push(low);
            prev_dash = false;
        } else if (low == '-' || low == '_' || low.is_whitespace()) && !out.is_empty() && !prev_dash
        {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The account flows the providers pages run: the 3-step add wizard, a login
/// code entry, and removal confirmation.
#[derive(Default)]
pub struct AccountsUi {
    /// The 3-step Add Account wizard (`providers:add`).
    pub wizard: Option<AddWizard>,
    /// The pasted-login code entry, by account instance id.
    pub codes: HashMap<String, TextEdit>,
    /// The sign-in flow running, by account instance id.
    pub login: Option<String>,
    /// Which account's "Remove account…" button is armed for confirmation.
    pub confirm_remove: Option<String>,
}

/// The providers an account does not stand for: one sign-in for the whole
/// client, so the overview lists them by name while they are on, as the TUI's
/// own overview does. `(page, usage instance, mark kind)`.
const SINGLE_PROVIDERS: [(&str, &str, &str); 2] = [
    ("provider:opencode", "opencode/opencode-go", "opencode"),
    ("provider:vibe", "vibe", "vibe"),
];

/// The providers overview: every account across providers, with plan usage,
/// the providers that have no accounts, plus the update lines.
pub fn overview(s: &State, theme: Theme, snapshot: &Snapshot, width: f32) -> Vec<El> {
    let t = theme.palette();
    let accounts = account_list(s.source.server());
    // One card per provider, as the providers mockup draws them: the
    // provider's mark and name in an identity column, its accounts (or the
    // client's own sign-in) stacked beside it.
    let mut kinds: Vec<String> = vec![];
    for account in &accounts {
        if !kinds.contains(&account.kind) {
            kinds.push(account.kind.clone());
        }
    }
    let update_run = s.source.server().provider_update_run();
    let cli_version = |kind: &str| -> Option<String> {
        let lookup = match kind {
            "chatgpt" => "codex",
            other => other,
        };
        let cli_bin = match kind {
            "claude" => "claude",
            "chatgpt" | "codex" => "codex",
            "antigravity" => "agy",
            "opencode" => "opencode",
            "vibe" => "vibe",
            other => other,
        };
        update_run
            .as_ref()?
            .items
            .iter()
            .find(|(id, _)| id == lookup)
            .and_then(|(_, status)| match status {
                ProviderUpdateItemStatus::Updated { after: Some(v), .. }
                | ProviderUpdateItemStatus::UpToDate { version: Some(v) } => {
                    Some(format!("{cli_bin} {v}"))
                }
                _ => None,
            })
    };
    let _ = cli_version;
    // One card, one row per account: the provider's mark and name over the
    // account, its usage beside it, every row top-aligned.
    // Rows read by provider name, then account, as the rail lists them.
    let mut keyed: Vec<(String, El)> = accounts
        .iter()
        .map(|a| {
            (
                format!(
                    "{}\u{0}{}",
                    super::nav_label(&format!("provider:{}", a.kind)).to_lowercase(),
                    a.label.to_lowercase()
                ),
                account_row(s, theme, a, width, true),
            )
        })
        .collect();
    for (page, instance, mark) in SINGLE_PROVIDERS {
        if provider_enabled(snapshot, page) {
            keyed.push((
                super::nav_label(page).to_lowercase(),
                single_provider_row(s, theme, page, instance, mark, true),
            ));
        }
    }
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    let _ = &kinds;
    let columns = page_columns(s.source.server(), true, "");
    let mut rows: Vec<El> = vec![usage_header(theme, IDENTITY_OVERVIEW, &columns)];
    rows.extend(keyed.into_iter().map(|(_, row)| row));
    let cards = vec![field::group("providers-accounts", None, None, rows, theme)];
    let head = row()
        .w_full()
        .items_center()
        .px(4.)
        .pt(8.)
        .child(
            text(message("settings.providers.accountsHeading"))
                .font(type_::SECTION)
                .color(t.ink_1),
        )
        .child(el().grow(1.))
        .child(
            text(language::desktop(
                "Percent used · resets in local time",
                "Porcentaje usado · renovación en hora local",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    let mut section = col().w_full().gap(8.).child(head).children(cards);
    section = section.child(
        text(language::desktop(
            "Each provider runs its official client with the account's own sign-in.",
            "Cada proveedor ejecuta su cliente oficial con la sesión propia de la cuenta.",
        ))
        .font(type_::SMALL)
        .color(t.ink_3)
        .pl(4.),
    );
    let mut out = vec![updates_strip(s, theme), section];
    if let Some(software) = software_section(s, theme) {
        out.push(software);
    }
    out
}

/// The updates strip at the top of the overview: shows pending updates with
/// `Update all`, switches immediately to a live updating bar when clicked,
/// and surfaces completion or errors cleanly once finished.
fn updates_strip(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let updates = s
        .source
        .server()
        .updates()
        .and_then(|arc| arc.as_ref().as_ref().ok().cloned());
    let run: Option<ProviderUpdateRun> = s.source.server().provider_update_run();
    let pending: Vec<String> = updates
        .as_ref()
        .map(|state| {
            state
                .providers
                .iter()
                .filter_map(|p| {
                    p.latest.as_ref().map(|latest| {
                        format!(
                            "{} {latest}",
                            super::nav_label(&format!("provider:{}", p.id))
                        )
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let updating = run.as_ref().is_some_and(|r| r.running);
    let finished_ok = run.as_ref().is_some_and(|r| !r.running && !r.had_error);
    let finished_err = run.as_ref().is_some_and(|r| !r.running && r.had_error);

    let (title, line, icon_bg, icon_el) = if updating {
        let names: Vec<String> = run
            .as_ref()
            .map(|r| {
                r.items
                    .iter()
                    .map(|(id, _)| super::nav_label(&format!("provider:{id}")).to_string())
                    .collect()
            })
            .unwrap_or_default();
        let n = names.len().max(1);
        let heading = if language::spanish() {
            format!(
                "Actualizando {n} {}…",
                if n == 1 { "cliente" } else { "clientes" }
            )
        } else {
            format!(
                "Updating {n} {}…",
                if n == 1 { "client" } else { "clients" }
            )
        };
        let sub = if names.is_empty() {
            language::tr(language::desktop(
                "Running provider updaters…",
                "Ejecutando actualizadores…",
            ))
            .to_string()
        } else {
            names.join(" · ")
        };
        (
            heading,
            sub,
            t.accent_soft,
            icon(&icons::REFRESH, 15.).color(t.accent_ink),
        )
    } else if finished_err {
        let summary = run
            .as_ref()
            .and_then(|r| r.summary.clone())
            .unwrap_or_else(|| {
                language::tr(language::desktop(
                    "One or more clients failed to update.",
                    "Uno o más clientes fallaron al actualizar.",
                ))
                .to_string()
            });
        (
            language::tr(language::desktop(
                "Some updates failed",
                "Algunas actualizaciones fallaron",
            ))
            .to_string(),
            summary,
            t.state_fail_soft,
            icon(&icons::FAIL, 15.).color(t.state_fail),
        )
    } else if !pending.is_empty() {
        let n = pending.len();
        (
            if language::spanish() {
                format!(
                    "{n} {} disponibles",
                    if n == 1 {
                        "actualización"
                    } else {
                        "actualizaciones"
                    }
                )
            } else {
                format!(
                    "{n} {} available",
                    if n == 1 { "update" } else { "updates" }
                )
            },
            pending.join(" · "),
            t.accent_soft,
            icon(&icons::DOWNLOAD, 15.).color(t.accent_ink),
        )
    } else if finished_ok {
        let summary = run
            .as_ref()
            .and_then(|r| r.summary.clone())
            .unwrap_or_else(|| {
                language::tr(language::desktop(
                    "All provider clients are up to date.",
                    "Todos los clientes están al día.",
                ))
                .to_string()
            });
        (
            language::tr(language::desktop("Updates installed", "Actualizado")).to_string(),
            summary,
            t.diff_add_soft,
            icon(&icons::CHECK, 15.).color(t.diff_add),
        )
    } else {
        (
            language::tr(language::desktop("Updates", "Actualizaciones")).to_string(),
            updates
                .as_ref()
                .map(UpdateState::line)
                .unwrap_or_else(|| message("settings.update.checking").to_string()),
            t.overlay_hover,
            icon(&icons::DOWNLOAD, 15.).color(t.ink_2),
        )
    };

    let mut body = col()
        .grow(1.)
        .min_w(0.)
        .gap(3.)
        .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
        .child(text(line).font(type_::SMALL).color(t.ink_3).truncate());

    if updating {
        body = body.child(
            row()
                .key("providers-updates-bar")
                .w(220.)
                .h(3.)
                .mt(3.)
                .radius(radius::FULL)
                .fill(t.overlay_pressed)
                .child(el().w(96.).h(3.).radius(radius::FULL).fill(t.accent)),
        );
    }

    let mut strip = row()
        .key("providers-updates")
        .w_full()
        .items_center()
        .gap(14.)
        .px(16.)
        .py(12.)
        .child(
            el().size(32., 32.)
                .center()
                .radius(radius::MD)
                .fill(icon_bg)
                .child(icon_el),
        )
        .child(body);

    if updating {
        strip = strip.child(
            field::secondary_button(
                "update-all-running",
                language::desktop("Updating…", "Actualizando…"),
                theme,
            )
            .disabled(true),
        );
    } else if !pending.is_empty() || finished_err {
        let label = if finished_err {
            language::desktop("Retry all", "Reintentar")
        } else {
            message("settings.providers.updateAllButton")
        };
        strip = strip.child(
            field::secondary_button("update-all", label, theme).on_press(|s: &mut State| {
                s.source.server_mut().update_all_providers();
                s.settings.collect(s.source.server_mut());
            }),
        );
    } else {
        strip = strip.child(
            field::secondary_button(
                "updates-check-again",
                language::desktop("Check again", "Comprobar"),
                theme,
            )
            .on_press(|s: &mut State| {
                s.source.server_mut().read_updates();
            }),
        );
    }

    col()
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(strip)
}

/// Per-client update status list matching `A-providers-updating-v3`, shown
/// while an update run is active or after one completes so the person sees
/// which clients updated, are up to date, or failed (with Copy log + Retry).
fn software_section(s: &State, theme: Theme) -> Option<El> {
    let run = s.source.server().provider_update_run()?;
    if run.items.is_empty() {
        return None;
    }
    let t = theme.palette();
    let mut rows: Vec<El> = Vec::new();
    for (id, status) in &run.items {
        let name = super::nav_label(&format!("provider:{id}")).to_string();
        let row_key = format!("software-{id}");
        let mut line = row()
            .key(&row_key)
            .w_full()
            .items_center()
            .gap(12.)
            .px(16.)
            .py(11.)
            .child(provider_tile(id, t))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .gap(1.)
                    .child(text(name).font(type_::UI_MEDIUM).color(t.ink_1))
                    .children(match status {
                        ProviderUpdateItemStatus::Updated {
                            before: Some(b),
                            after: Some(a),
                        } => Some(
                            text(format!("{b} → {a}"))
                                .font(type_::CODE_UI)
                                .color(t.ink_3),
                        ),
                        ProviderUpdateItemStatus::Updated {
                            before: None,
                            after: Some(a),
                        }
                        | ProviderUpdateItemStatus::UpToDate { version: Some(a) } => {
                            Some(text(a.clone()).font(type_::CODE_UI).color(t.ink_3))
                        }
                        _ => None,
                    }),
            );
        let right = match status {
            ProviderUpdateItemStatus::Updating => row()
                .items_center()
                .gap(10.)
                .child(
                    row()
                        .w(88.)
                        .h(3.)
                        .radius(radius::FULL)
                        .fill(t.overlay_pressed)
                        .child(el().w(38.).h(3.).radius(radius::FULL).fill(t.accent)),
                )
                .child(field::status_dot(
                    field::Status::Running,
                    language::desktop("Installing", "Instalando"),
                    t,
                )),
            ProviderUpdateItemStatus::Updated { .. } => row()
                .items_center()
                .gap(5.)
                .child(icon(&icons::CHECK, 12.).color(t.diff_add))
                .child(
                    text(language::desktop("Updated", "Actualizado"))
                        .font(type_::SMALL)
                        .color(t.diff_add),
                ),
            ProviderUpdateItemStatus::UpToDate { .. } => row()
                .items_center()
                .gap(5.)
                .child(icon(&icons::CHECK, 12.).color(t.ink_3))
                .child(
                    text(language::desktop("Up to date", "Al día"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                ),
            ProviderUpdateItemStatus::Failed { .. } => {
                let retry_id = id.clone();
                row()
                    .items_center()
                    .gap(8.)
                    .child(field::status_dot(
                        field::Status::Fail,
                        language::desktop("Update failed", "Error al actualizar"),
                        t,
                    ))
                    .child(
                        field::secondary_button(
                            &format!("{row_key}-retry"),
                            language::desktop("Retry", "Reintentar"),
                            theme,
                        )
                        .on_press(move |s: &mut State| {
                            s.source.server_mut().update_provider(&retry_id);
                        }),
                    )
            }
        };
        line = line.child(right);
        let mut block = col().w_full().child(line);
        if let ProviderUpdateItemStatus::Failed { error } = status {
            let copy_text = error.clone();
            block = block.child(
                row().w_full().px(16.).pb(12.).child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.)
                        .px(12.)
                        .py(9.)
                        .radius(radius::MD)
                        .fill(t.state_fail_soft)
                        .border(1., t.state_fail.alpha(0.32))
                        .child(icon(&icons::FAIL, 14.).color(t.state_fail))
                        .child(
                            text(error.clone())
                                .font(type_::SMALL)
                                .color(t.state_fail_ink)
                                .grow(1.)
                                .min_w(0.)
                                .wrap(),
                        )
                        .child(
                            field::secondary_button(
                                &format!("{row_key}-copy-log"),
                                language::desktop("Copy log", "Copiar"),
                                theme,
                            )
                            .on_press_tx(
                                move |_: &mut State, tx: &mut rune::Tx| {
                                    tx.copy(copy_text.clone());
                                },
                            ),
                        ),
                ),
            );
        }
        rows.push(block);
    }

    let head = row().w_full().items_center().px(4.).pt(6.).child(
        text(language::desktop("Software", "Software"))
            .font(type_::SECTION)
            .color(t.ink_1),
    );
    let mut card = col()
        .key("providers-software")
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    for (at, one) in rows.into_iter().enumerate() {
        if at > 0 {
            card = card.child(row().px(16.).child(el().w_full().h(1.).fill(t.line_1)));
        }
        card = card.child(one);
    }
    Some(col().w_full().gap(8.).child(head).child(card))
}

/// One provider's page: its accounts first, then the generic renderer's rows
/// (added by the caller).
pub fn page(s: &State, theme: Theme, snapshot: &Snapshot, width: f32) -> Vec<El> {
    let _ = snapshot;
    let ui = &s.settings;
    let kind = ui
        .page
        .strip_prefix("provider:")
        .unwrap_or_default()
        .to_string();
    let accounts: Vec<ProviderAccountSummary> = account_list(s.source.server())
        .into_iter()
        .filter(|account| account.kind == kind)
        .collect();
    let mut rows: Vec<El> = Vec::new();
    if !accounts.is_empty() {
        let columns = page_columns(s.source.server(), false, &kind);
        rows.push(usage_header(theme, IDENTITY_PAGE, &columns));
    }
    for account in &accounts {
        rows.push(account_block(s, theme, account, width));
    }
    if accounts.is_empty() && !ACCOUNT_KINDS.contains(&kind.as_str()) {
        return vec![];
    }
    let t = theme.palette();
    if accounts.is_empty() {
        let page = format!("provider:{kind}");
        let name = super::nav_label(&page);
        rows.push(
            col()
                .w_full()
                .px(16.)
                .py(16.)
                .gap(2.)
                .child(
                    text(if language::spanish() {
                        format!("Sin cuentas de {name}")
                    } else {
                        format!("No {name} accounts yet")
                    })
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1),
                )
                .child(
                    text(language::desktop(
                        "Add one to sign in with its own client, or to run several side by side.",
                        "Añade una para iniciar sesión con su propio cliente, o para usar varias a la vez.",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        );
    }
    let head = row()
        .w_full()
        .h(28.)
        .items_center()
        .px(2.)
        .child(
            text(message("settings.providers.accountsHeading"))
                .font(type_::SECTION)
                .color(t.ink_1),
        )
        .child(el().grow(1.))
        .child(add_button(theme, Some(kind.clone())));
    vec![
        col()
            .w_full()
            .gap(8.)
            .child(head)
            .child(field::group(
                &format!("provider-{}-accounts", kind),
                None,
                None,
                rows,
                theme,
            ))
            .child(
                text(language::desktop(
                    "Each provider runs its official client with the account's own sign-in.",
                    "Cada proveedor ejecuta su cliente oficial con la sesión propia de la cuenta.",
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .px(4.),
            ),
    ]
}

fn account_list(source: &dyn ThreadSource) -> Vec<ProviderAccountSummary> {
    source
        .provider_accounts()
        .and_then(|arc| match arc.as_ref() {
            Ok(accounts) => Some(accounts.clone()),
            Err(_) => None,
        })
        .unwrap_or_default()
}

/// Opens the v3 3-step Add Account wizard (`providers:add`).
pub fn open_add_wizard(s: &mut State, kind: Option<String>) {
    let locked = kind.is_some();
    let kind = kind.unwrap_or_else(|| ACCOUNT_KINDS[0].to_string());
    s.settings.accounts.wizard = Some(AddWizard::new(kind, locked));
    s.settings.page = "providers:add".into();
}

/// The "+ Add account" button of the Providers overview header.
pub(super) fn add_header_button(theme: Theme) -> El {
    add_button(theme, None)
}

/// "+ Add account": a normal button in a page or section header, opening
/// the wizard on `kind` when the page is one provider's.
pub(super) fn add_button(theme: Theme, kind: Option<String>) -> El {
    let t = theme.palette();
    let label = language::tr(language::desktop("Add account", "Añadir cuenta"));
    button(
        row().h(28.).px(12.).gap(6.).items_center(),
        "providers-account-add",
        &label,
        t,
    )
    .radius(radius::SM)
    .fill(t.surface_raised_2)
    .border(1., t.line_2)
    .on_press(move |s: &mut State| open_add_wizard(s, kind.clone()))
    .child(icon(&icons::PLUS, 11.).color(t.ink_2))
    .child(text(label).font(type_::UI_MEDIUM).color(t.ink_1))
}

/// Full-page 3-step Add Account onboarding flow (`B1 → B2 → B3` in v3 mockups).
pub(super) fn add_wizard_page(s: &State, theme: Theme) -> Vec<El> {
    let wizard = s
        .settings
        .accounts
        .wizard
        .clone()
        .unwrap_or_else(|| AddWizard::new(ACCOUNT_KINDS[0].to_string(), false));
    let steps = wizard_steps_bar(wizard.step, theme);
    let body = match wizard.step {
        AddStep::Details => wizard_step_details(s, theme, &wizard),
        AddStep::SignIn => wizard_step_signin(s, theme, &wizard),
        AddStep::Done => wizard_step_done(s, theme, &wizard),
    };
    vec![
        col()
            .key("account-add-wizard")
            .w_full()
            .max_w(640.)
            .self_center()
            .gap(22.)
            .child(steps)
            .child(body),
    ]
}

fn wizard_steps_bar(active: AddStep, theme: Theme) -> El {
    let t = theme.palette();
    let active_idx = match active {
        AddStep::Details => 0,
        AddStep::SignIn => 1,
        AddStep::Done => 2,
    };
    let labels = [
        language::desktop("1 · Account", "1 · Cuenta"),
        language::desktop("2 · Sign in", "2 · Iniciar sesión"),
        language::desktop("3 · Done", "3 · Listo"),
    ];
    let mut bar = row().key("account-add-steps").w_full().gap(10.);
    for (idx, label) in labels.into_iter().enumerate() {
        let seg_color = if idx == active_idx {
            t.accent
        } else if idx < active_idx {
            t.ink_2
        } else {
            t.line_2
        };
        let label_color = if idx == active_idx { t.ink_1 } else { t.ink_3 };
        bar = bar.child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(6.)
                .child(el().w_full().h(2.).radius(radius::FULL).fill(seg_color))
                .child(text(label).font(type_::MICRO).color(label_color)),
        );
    }
    bar
}

fn provider_cli_label(kind: &str) -> &'static str {
    match kind {
        "claude" => "claude",
        "chatgpt" => "codex",
        "antigravity" => "agy",
        _ => "",
    }
}

fn wizard_step_details(s: &State, theme: Theme, wizard: &AddWizard) -> El {
    let t = theme.palette();
    let heading_style = rune::TextStyle::new(16., 600.).lh(22.);
    let intro = col()
        .w_full()
        .gap(4.)
        .child(
            text(language::desktop(
                "Which account do you want to add?",
                "¿Qué cuenta quieres añadir?",
            ))
            .font(heading_style)
            .color(t.ink_1),
        )
        .child(
            text(language::desktop(
                "You sign in through the provider's own client. Moxen never sees your password.",
                "Inicias sesión a través del cliente oficial del proveedor. Moxen nunca ve tu contraseña.",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );

    let updates = s
        .source
        .server()
        .updates()
        .and_then(|arc| arc.as_ref().as_ref().ok().cloned());
    let mut radio_card = col()
        .key("account-add-providers")
        .w_full()
        .radius(radius::LG)
        .clip_rounded(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    for (idx, kind) in ACCOUNT_KINDS.iter().enumerate() {
        if idx > 0 {
            radio_card = radio_card.child(el().w_full().h(1.).fill(t.line_1));
        }
        let chosen = wizard.kind == *kind;
        let name = super::nav_label(&format!("provider:{kind}")).to_string();
        let cli = provider_cli_label(kind);
        let ver = updates.as_ref().and_then(|u| {
            let lookup = if *kind == "chatgpt" { "codex" } else { *kind };
            u.providers
                .iter()
                .find(|p| p.id == lookup)
                .and_then(|p| p.latest.as_deref())
        });
        let right_hint = match ver {
            Some(v) => format!("{cli} {v}"),
            None => cli.to_string(),
        };
        let radio_dot = if chosen {
            el().size(15., 15.)
                .center()
                .radius(radius::FULL)
                .fill(t.accent)
                .child(
                    el().size(5., 5.)
                        .radius(radius::FULL)
                        .fill(t.surface_canvas),
                )
        } else {
            el().size(15., 15.)
                .radius(radius::FULL)
                .border(1.5, t.line_2)
        };
        let pick_kind = (*kind).to_string();
        let opt = button(
            row().w_full().h(44.).px(14.).items_center().gap(12.),
            &format!("account-add-kind-{kind}"),
            &name,
            t,
        )
        .fill(if chosen {
            t.overlay_selected
        } else {
            rune::Color::TRANSPARENT
        })
        .hover_fill(if chosen {
            t.overlay_selected
        } else {
            t.overlay_hover
        })
        .checked(chosen)
        .disabled(wizard.locked && !chosen)
        .on_press(move |s: &mut State| {
            if let Some(w) = s.settings.accounts.wizard.as_mut() {
                w.kind = pick_kind.clone();
                w.error = None;
                w.suggestion = None;
            }
        })
        .child(radio_dot)
        .child(provider_tile(kind, t))
        .child(
            text(name)
                .font(if chosen { type_::UI_MEDIUM } else { type_::UI })
                .color(t.ink_1)
                .grow(1.),
        )
        .child(text(right_hint).font(type_::CODE_UI).color(t.ink_3));
        radio_card = radio_card.child(opt);
    }

    let provider_section = col()
        .w_full()
        .gap(8.)
        .child(
            text(language::desktop("Provider", "Proveedor"))
                .font(type_::SMALL)
                .color(t.ink_2),
        )
        .child(radio_card);

    let prefix = format!("{}/", wizard.kind);
    let slug_preview = {
        let slug = wizard.resolved_slug();
        if slug.is_empty() {
            "work".to_string()
        } else {
            slug
        }
    };
    let folder_preview = format!("~/.moxen/accounts/{}/{}", wizard.kind, slug_preview);

    let name_input = text_input(&wizard.name, type_::UI)
        .key("account-add-label")
        .w_full()
        .h(32.)
        .px(10.)
        .py(6.)
        .single_line()
        .label(language::desktop("Name", "Nombre"))
        .placeholder("Studio", t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border(1., t.line_2)
        .on_edit(|s: &mut State| {
            let w = s
                .settings
                .accounts
                .wizard
                .get_or_insert_with(|| AddWizard::new(ACCOUNT_KINDS[0].to_string(), false));
            w.error = None;
            w.suggestion = None;
            &mut w.name
        });

    let id_input = text_input(&wizard.id, type_::CODE_UI)
        .key("account-add-id")
        .grow(1.)
        .h(18.)
        .single_line()
        .label(language::desktop("Account ID", "ID de cuenta"))
        .placeholder(&slug_preview, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .on_edit(|s: &mut State| {
            let w = s
                .settings
                .accounts
                .wizard
                .get_or_insert_with(|| AddWizard::new(ACCOUNT_KINDS[0].to_string(), false));
            w.id_edited = true;
            w.error = None;
            w.suggestion = None;
            &mut w.id
        });
    let id_border = if wizard.error.is_some() {
        t.state_fail
    } else {
        t.line_2
    };
    let id_box = row()
        .w_full()
        .h(32.)
        .px(10.)
        .gap(1.)
        .items_center()
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border(1., id_border)
        .child(text(prefix).font(type_::CODE_UI).color(t.ink_3))
        .child(id_input);

    let fields_row = row()
        .w_full()
        .gap(16.)
        .items_start()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(6.)
                .child(
                    text(language::desktop("Name", "Nombre"))
                        .font(type_::SMALL)
                        .color(t.ink_2),
                )
                .child(name_input)
                .child(
                    text(language::desktop(
                        "Shown in the model picker",
                        "Visible en el selector de modelos",
                    ))
                    .font(type_::MICRO)
                    .color(t.ink_3),
                ),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(6.)
                .child(
                    row()
                        .items_center()
                        .gap(6.)
                        .child(text("ID").font(type_::SMALL).color(t.ink_2))
                        .child(
                            text(language::desktop("from the name", "del nombre"))
                                .font(type_::MICRO)
                                .color(t.ink_3),
                        ),
                )
                .child(id_box)
                .child(
                    text(language::desktop(
                        "Lowercase letters, digits and dashes",
                        "Letras minúsculas, dígitos y guiones",
                    ))
                    .font(type_::MICRO)
                    .color(t.ink_3),
                ),
        );

    let folder_line = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(icon(&icons::FOLDER, 13.).color(t.ink_3))
        .child(
            text(language::desktop(
                "Signs in to its own folder",
                "Inicia sesión en su propia carpeta",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        )
        .child(
            text(folder_preview)
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .truncate(),
        );

    let provider_name = super::nav_label(&format!("provider:{}", wizard.kind)).to_string();
    let continue_label = if language::spanish() {
        format!("Continuar en {provider_name}")
    } else {
        format!("Continue in {provider_name}")
    };
    let can_continue = !wizard.resolved_slug().is_empty();
    let mut actions = row()
        .w_full()
        .pt(16.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .items_center()
        .child(
            button(
                row().h(30.).px(4.).items_center(),
                "account-add-cancel",
                language::desktop("Cancel", "Cancelar"),
                t,
            )
            .on_press(|s: &mut State| {
                s.settings.accounts.wizard = None;
                s.settings.open_page(s.source.server_mut(), "providers");
            })
            .child(
                text(language::desktop("Cancel", "Cancelar"))
                    .font(type_::UI)
                    .color(t.ink_2),
            ),
        )
        .child(el().grow(1.))
        .child(
            button(
                row().h(32.).px(14.).gap(6.).items_center(),
                "account-add-save",
                &continue_label,
                t,
            )
            .radius(radius::SM)
            .fill(if can_continue {
                t.ink_1
            } else {
                t.overlay_hover
            })
            .hover_fill(if can_continue {
                t.ink_2
            } else {
                t.overlay_hover
            })
            .disabled(!can_continue)
            .on_press(submit_add_wizard_step1)
            .child(
                text(continue_label)
                    .font(type_::UI_MEDIUM)
                    .color(if can_continue {
                        t.surface_canvas
                    } else {
                        t.ink_disabled
                    }),
            )
            .child(icon(&icons::EXTERNAL, 12.).color(if can_continue {
                t.surface_canvas
            } else {
                t.ink_disabled
            })),
        );

    let mut page = col()
        .w_full()
        .gap(18.)
        .child(intro)
        .child(provider_section)
        .child(fields_row)
        .child(folder_line);

    if let Some(error) = &wizard.error {
        let mut notice = row()
            .key("account-add-error")
            .w_full()
            .items_center()
            .gap(10.)
            .px(12.)
            .py(9.)
            .radius(radius::MD)
            .fill(t.state_fail_soft)
            .border(1., t.state_fail.alpha(0.32))
            .child(icon(&icons::FAIL, 14.).color(t.state_fail))
            .child(
                text(error.clone())
                    .font(type_::SMALL)
                    .color(t.state_fail_ink)
                    .grow(1.)
                    .wrap(),
            );
        if let Some(suggested) = &wizard.suggestion {
            let pick = suggested.clone();
            let use_label = format!("{} {suggested}", language::desktop("Use", "Usar"));
            notice = notice.child(
                field::secondary_button("account-add-use-suggestion", &use_label, theme).on_press(
                    move |s: &mut State| {
                        if let Some(w) = s.settings.accounts.wizard.as_mut() {
                            w.id = TextEdit::new(pick.clone());
                            w.id_edited = true;
                            w.error = None;
                            w.suggestion = None;
                        }
                    },
                ),
            );
        }
        page = page.child(notice);
    }

    if let Some(err) = s.settings.errors.get("account-add") {
        page = page.child(field::inline_notice(
            "account-add-server-error",
            err,
            true,
            t,
        ));
    }

    let _ = &mut actions;
    page.child(actions)
}

fn submit_add_wizard_step1(s: &mut State) {
    let Some(mut wizard) = s.settings.accounts.wizard.clone() else {
        return;
    };
    let slug = wizard.resolved_slug();
    if slug.is_empty() {
        wizard.error = Some(
            language::tr(language::desktop(
                "Enter a name or lowercase ID for this account.",
                "Escribe un nombre o un ID en minúsculas para esta cuenta.",
            ))
            .to_string(),
        );
        s.settings.accounts.wizard = Some(wizard);
        return;
    }
    let instance_id = format!("{}/{slug}", wizard.kind);
    let existing = account_list(s.source.server());
    if existing.iter().any(|a| a.instance_id == instance_id) {
        let mut n = 2usize;
        let mut candidate = format!("{slug}-{n}");
        while existing
            .iter()
            .any(|a| a.instance_id == format!("{}/{candidate}", wizard.kind))
        {
            n += 1;
            candidate = format!("{slug}-{n}");
        }
        wizard.error = Some(if language::spanish() {
            format!("Ya existe una cuenta con el ID {instance_id}.")
        } else {
            format!("An account with ID {instance_id} already exists.")
        });
        wizard.suggestion = Some(candidate);
        s.settings.accounts.wizard = Some(wizard);
        return;
    }
    let label = wizard.resolved_name();
    let mut payload = serde_json::json!({
        "kind": wizard.kind,
        "id": slug,
        "label": label,
    });
    if slug != "default" {
        let managed = format!("~/.moxen/accounts/{}/{}", wizard.kind, slug);
        if wizard.kind == "claude" {
            payload["homePath"] = managed.into();
        } else if wizard.kind == "chatgpt" {
            payload["codexHomePath"] = managed.into();
        }
    }
    s.source.server_mut().save_provider_account(payload);
    start_login(s, &wizard.kind, &slug);
    let now = std::time::Instant::now();
    wizard.id = TextEdit::new(slug.clone());
    wizard.name = TextEdit::new(label);
    wizard.error = None;
    wizard.suggestion = None;
    wizard.instance_id = Some(instance_id);
    wizard.pending_account = Some((wizard.kind.clone(), slug));
    wizard.started_at = Some(now);
    wizard.last_poll = Some(now);
    wizard.step = AddStep::SignIn;
    s.settings.accounts.wizard = Some(wizard);
}

fn wizard_step_signin(s: &State, theme: Theme, wizard: &AddWizard) -> El {
    let t = theme.palette();
    let provider_name = super::nav_label(&format!("provider:{}", wizard.kind)).to_string();
    let slug = wizard.resolved_slug();
    let folder = format!("~/.moxen/accounts/{}/{}", wizard.kind, slug);
    let elapsed_secs = wizard
        .started_at
        .map(|at| at.elapsed().as_secs())
        .unwrap_or(0);
    let timer = format!("{}:{:02}", elapsed_secs / 60, elapsed_secs % 60);
    let heading_style = rune::TextStyle::new(16., 600.).lh(22.);

    let badge = el()
        .size(56., 56.)
        .center()
        .radius(radius::FULL)
        .fill(t.surface_raised)
        .border(2., t.accent)
        .child(provider_tile(&wizard.kind, t));

    let heading = if language::spanish() {
        format!("Termina de iniciar sesión en {provider_name}")
    } else {
        format!("Finish signing in to {provider_name}")
    };
    let subtitle = if language::spanish() {
        format!(
            "{provider_name} abrió su página de inicio de sesión en tu navegador. Esta página avanza sola cuando se confirme la cuenta."
        )
    } else {
        format!(
            "{provider_name} opened its sign-in page in your browser. This page moves on by itself once the client confirms the account."
        )
    };

    let mut checks = col()
        .key("account-add-signin-steps")
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(
            row()
                .w_full()
                .px(16.)
                .py(12.)
                .items_center()
                .gap(10.)
                .child(icon(&icons::CHECK, 13.).color(t.diff_add))
                .child(
                    text(language::desktop("Made the folder", "Carpeta creada"))
                        .font(type_::UI)
                        .color(t.ink_1),
                )
                .child(text(folder).font(type_::CODE_UI).color(t.ink_3).truncate()),
        )
        .child(el().w_full().h(1.).fill(t.line_1))
        .child(
            row()
                .w_full()
                .px(16.)
                .py(12.)
                .items_center()
                .gap(10.)
                .child(icon(&icons::CHECK, 13.).color(t.diff_add))
                .child(
                    text(if language::spanish() {
                        format!("Inicio de sesión de {provider_name} iniciado")
                    } else {
                        format!("Started {provider_name}'s sign-in")
                    })
                    .font(type_::UI)
                    .color(t.ink_1),
                ),
        )
        .child(el().w_full().h(1.).fill(t.line_1))
        .child(
            row()
                .w_full()
                .px(16.)
                .py(12.)
                .items_center()
                .gap(10.)
                .child(el().size(8., 8.).radius(radius::FULL).fill(t.state_run))
                .child(
                    text(language::desktop(
                        "Waiting for you in the browser",
                        "Esperando a que confirmes en el navegador",
                    ))
                    .font(type_::UI)
                    .color(t.ink_1)
                    .grow(1.),
                )
                .child(
                    text(timer)
                        .font(type_::CODE_UI.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
        );

    if let Some(instance) = wizard.instance_id.as_deref()
        && let Some(acct) = account_list(s.source.server())
            .into_iter()
            .find(|a| a.instance_id == instance)
        && s.settings.accounts.login.is_some()
    {
        checks = checks.child(el().w_full().h(1.).fill(t.line_1)).child(
            row()
                .w_full()
                .px(16.)
                .py(10.)
                .child(login_code_row(s, theme, &acct)),
        );
    }

    let (reopen_kind, reopen_id) = (wizard.kind.clone(), slug);
    let actions = row()
        .w_full()
        .pt(16.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .items_center()
        .gap(10.)
        .child(
            button(
                row().h(30.).px(4.).items_center(),
                "account-add-cancel-signin",
                language::desktop("Cancel sign-in", "Cancelar inicio de sesión"),
                t,
            )
            .on_press(|s: &mut State| {
                s.settings.abort_pending_wizard(s.source.server_mut());
                if let Some(w) = s.settings.accounts.wizard.as_mut() {
                    w.step = AddStep::Details;
                    w.started_at = None;
                    w.instance_id = None;
                }
            })
            .child(
                text(language::desktop(
                    "Cancel sign-in",
                    "Cancelar inicio de sesión",
                ))
                .font(type_::UI)
                .color(t.ink_2),
            ),
        )
        .child(el().grow(1.))
        .child(
            field::secondary_button(
                "account-add-reopen",
                language::desktop("Open the sign-in page again", "Abrir de nuevo"),
                theme,
            )
            .on_press(move |s: &mut State| {
                start_login(s, &reopen_kind, &reopen_id);
            }),
        )
        .child(
            field::secondary_button(
                "account-add-finish-check",
                language::desktop("Check status", "Comprobar estado"),
                theme,
            )
            .on_press(|s: &mut State| {
                s.source.server_mut().read_provider_accounts();
                s.source.server_mut().refresh_limits();
            }),
        );

    col()
        .w_full()
        .gap(18.)
        .items_center()
        .child(
            col()
                .w_full()
                .items_center()
                .gap(10.)
                .pt(8.)
                .child(badge)
                .child(text(heading).font(heading_style).color(t.ink_1))
                .child(
                    text(subtitle)
                        .font(type_::SMALL)
                        .color(t.ink_3)
                        .max_w(480.)
                        .align(rune::Align::Center)
                        .wrap(),
                ),
        )
        .child(checks)
        .child(actions)
}

fn wizard_step_done(s: &State, theme: Theme, wizard: &AddWizard) -> El {
    let t = theme.palette();
    let heading_style = rune::TextStyle::new(16., 600.).lh(22.);
    let instance_id = wizard
        .instance_id
        .clone()
        .unwrap_or_else(|| format!("{}/{}", wizard.kind, wizard.resolved_slug()));
    let account = account_list(s.source.server())
        .into_iter()
        .find(|a| a.instance_id == instance_id);
    let display_name = account
        .as_ref()
        .map(|a| a.label.clone())
        .unwrap_or_else(|| wizard.resolved_name());
    let folder = account
        .as_ref()
        .and_then(|a| a.home_path.as_deref().map(shorten_home))
        .unwrap_or_else(|| {
            format!(
                "~/.moxen/accounts/{}/{}",
                wizard.kind,
                wizard.resolved_slug()
            )
        });

    let header = row()
        .w_full()
        .items_center()
        .gap(12.)
        .child(
            el().size(36., 36.)
                .center()
                .radius(radius::FULL)
                .fill(t.diff_add_soft)
                .child(icon(&icons::CHECK, 16.).color(t.diff_add)),
        )
        .child(
            col()
                .gap(2.)
                .child(
                    text(if language::spanish() {
                        format!("{display_name} está lista")
                    } else {
                        format!("{display_name} is ready")
                    })
                    .font(heading_style)
                    .color(t.ink_1),
                )
                .child(
                    text(language::desktop(
                        "Pick it in the model picker when you start a thread.",
                        "Elígela en el selector de modelos al empezar un hilo.",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        );

    let receipt_row = |label: &str, value: String, mono: bool| {
        row()
            .w_full()
            .px(16.)
            .py(11.)
            .items_center()
            .gap(16.)
            .child(
                text(label)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .w(120.)
                    .min_w(120.),
            )
            .child(
                text(value)
                    .font(if mono { type_::CODE_UI } else { type_::UI })
                    .color(t.ink_1)
                    .truncate(),
            )
    };

    let mut receipt_rows: Vec<El> = Vec::new();
    if let Some(email) = account.as_ref().and_then(|a| a.email.clone()) {
        receipt_rows.push(receipt_row(
            language::desktop("Signed in as", "Sesión"),
            email,
            false,
        ));
    }
    if let Some(plan) = account.as_ref().and_then(|a| a.plan_type.clone()) {
        receipt_rows.push(receipt_row(language::desktop("Plan", "Plan"), plan, false));
    }
    receipt_rows.push(receipt_row("ID", instance_id.clone(), true));
    receipt_rows.push(receipt_row(
        language::desktop("Folder", "Carpeta"),
        folder,
        true,
    ));
    let mut receipt = col()
        .key("account-add-receipt")
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1);
    for (idx, row_el) in receipt_rows.into_iter().enumerate() {
        if idx > 0 {
            receipt = receipt.child(el().w_full().h(1.).fill(t.line_1));
        }
        receipt = receipt.child(row_el);
    }

    let actions = row()
        .w_full()
        .pt(16.)
        .border_sides([1., 0., 0., 0.], t.line_1)
        .items_center()
        .child(
            field::link_button(
                "account-add-another",
                language::desktop("Add another account", "Añadir otra cuenta"),
                t,
            )
            .on_press(|s: &mut State| {
                s.settings.accounts.wizard =
                    Some(AddWizard::new(ACCOUNT_KINDS[0].to_string(), false));
            }),
        )
        .child(el().grow(1.))
        .child(
            field::primary_button("account-add-done", language::desktop("Done", "Listo"), t)
                .on_press(|s: &mut State| {
                    s.settings.accounts.wizard = None;
                    s.settings.open_page(s.source.server_mut(), "providers");
                }),
        );

    let mut out = col().w_full().gap(18.).child(header).child(receipt);
    if let Some(acct) = account.as_ref() {
        out = out.child(
            col()
                .w_full()
                .gap(8.)
                .child(
                    text(language::desktop(
                        "First reading · percent used",
                        "Primera lectura · porcentaje usado",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                )
                .child(
                    row()
                        .w_full()
                        .px(16.)
                        .py(12.)
                        .radius(radius::LG)
                        .fill(t.surface_raised)
                        .border(1., t.line_1)
                        .child(usage_windows(s.source.server(), theme, &acct.instance_id)),
                ),
        );
    }
    out.child(actions)
}

/// One account: the header (who, which plan, in use or a switch), the plan
/// usage bars, and its actions.
pub(super) fn account_block(
    s: &State,
    theme: Theme,
    account: &ProviderAccountSummary,
    width: f32,
) -> El {
    account_row(s, theme, account, width, false)
}

/// An account's row; `tile` draws the provider's mark, which a provider
/// card already shows in its identity column.
fn account_row(
    s: &State,
    theme: Theme,
    account: &ProviderAccountSummary,
    _width: f32,
    tile: bool,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    // On the overview the provider names the row and the account sits
    // under it; on a provider's own page the account names the row.
    let overview = tile;
    let mut name_line = row().w_full().min_w(0.).items_center().gap(6.).child(
        text(if overview {
            super::nav_label(&format!("provider:{}", account.kind)).to_string()
        } else {
            account.label.clone()
        })
        .font(type_::UI_MEDIUM)
        .color(t.ink_1)
        .shrink()
        .truncate(),
    );
    if !overview && let Some(plan) = &account.plan_type {
        name_line = name_line.child(plan_tag(plan, t));
    }
    let mut name_col = col().grow(1.).min_w(0.).gap(2.).child(name_line);
    let email = account.email.as_ref().filter(|e| **e != account.label);
    let second: Option<El> = if overview {
        let mut line = row().w_full().min_w(0.).items_center().gap(6.).child(
            text(account.label.clone())
                .font(type_::SMALL)
                .color(t.ink_2),
        );
        if let Some(plan) = &account.plan_type {
            line = line.child(plan_tag(plan, t));
        }
        if let Some(email) = email {
            line = line.child(
                text(format!("· {email}"))
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .shrink()
                    .min_w(0.)
                    .truncate(),
            );
        }
        Some(line)
    } else {
        email.map(|email| {
            text(email.clone())
                .w_full()
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate()
        })
    };
    name_col = name_col.children(second);
    if let Some(reason) = &account.disabled_reason {
        name_col = name_col.child(field::status_dot(field::Status::Fail, reason, t));
    } else if ui.accounts.login.as_deref() == Some(account.instance_id.as_str()) {
        name_col = name_col.child(
            text(message("settings.providers.signingIn"))
                .font(type_::SMALL)
                .color(t.state_wait_ink),
        );
    } else if !account.enabled {
        name_col = name_col.child(
            text(message("settings.providers.disabled"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    }
    let left_w = if overview {
        IDENTITY_OVERVIEW
    } else {
        IDENTITY_PAGE
    };
    let left = row()
        .w(left_w)
        .min_w(left_w)
        .max_w(left_w)
        .items_start()
        .gap(10.)
        .children(overview.then(|| provider_tile(&account.kind, t)))
        .child(name_col);

    // Signed-out accounts surface their state right in the centre column
    // with a quick Sign in again link, as the v3 providers mockup draws it.
    let signed_out = account.signed_in == Some(false) && account.disabled_reason.is_none();
    let centre = if signed_out {
        row()
            .grow(1.)
            .min_w(0.)
            .items_center()
            .child(field::status_dot(
                field::Status::Warn,
                language::desktop("Signed out", "Sin sesión"),
                t,
            ))
    } else {
        usage_cells(
            s.source.server(),
            theme,
            &account.instance_id,
            &page_columns(s.source.server(), tile, &account.kind),
        )
    };

    let siblings = account_list(s.source.server())
        .iter()
        .filter(|a| a.kind == account.kind)
        .count();
    let mut actions = row().items_center().gap(8.);
    if signed_out {
        let (kind, id) = (account.kind.clone(), account.id.clone());
        let again = language::tr(language::desktop("Sign in again", "Iniciar sesión"));
        actions = actions.child(
            button(
                row().h(24.).px(8.).items_center(),
                &format!("{key}-signin-again"),
                &again,
                t,
            )
            .on_press(move |s: &mut State| {
                start_login(s, &kind, &id);
            })
            .child(text(again).font(type_::SMALL).color(t.accent_ink)),
        );
    } else if account.enabled && account.disabled_reason.is_none() && siblings > 1 {
        actions = actions.child(
            row()
                .items_center()
                .gap(5.)
                .child(icon(&icons::CHECK, 12.).color(t.state_done))
                .child(
                    text(language::desktop("In use", "En uso"))
                        .font(type_::SMALL)
                        .color(t.ink_2),
                ),
        );
    }
    let page = format!("account:{}", account.instance_id);
    actions = actions.child(
        button(
            row().size(24., 24.).center(),
            &format!("{key}-open"),
            &format!("Settings of {}", account.label),
            t,
        )
        .on_press(move |s: &mut State| s.settings.open_page(s.source.server_mut(), &page))
        .child(icon(&icons::RIGHT, 12.).color(t.ink_3)),
    );
    let mut block = col().key(&key).w_full();
    if ui.hit.as_deref() == Some(account.label.as_str()) {
        block = block.fill(t.accent_soft);
    }
    block.child(
        row()
            .w_full()
            .items_start()
            .gap(16.)
            .px(16.)
            .py(14.)
            .child(left)
            .child(centre)
            .child(actions),
    )
}

/// The identity column of an overview row (mark, provider, account) and of
/// a provider page's row (account alone), so usage starts on one edge.
const IDENTITY_OVERVIEW: f32 = 250.;
const IDENTITY_PAGE: f32 = 236.;

fn start_login(s: &mut State, kind: &str, id: &str) {
    if kind == "chatgpt" {
        s.source.server_mut().start_chatgpt_login(id, None);
    } else {
        s.source.server_mut().start_provider_account_login(kind, id);
    }
    if let Some(pending) = s.source.server_mut().pending_account_login() {
        s.settings.accounts.login = Some(pending.session_id);
    }
    s.settings.collect(s.source.server_mut());
}

/// The dedicated v3 account page (Usage cards + Account facts card).
/// Per-account settings (if any) follow in `pages.rs`, then [`account_remove_row`].
pub(super) fn account_page(
    s: &State,
    theme: Theme,
    account: &ProviderAccountSummary,
    _width: f32,
) -> Vec<El> {
    let t = theme.palette();
    let ui = &s.settings;
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));

    // 1. Usage section: side-by-side large metric tiles inside one raised card.
    let usage_head = row()
        .w_full()
        .items_center()
        .px(4.)
        .pt(4.)
        .child(
            text(language::tr(language::desktop("Usage", "Uso")))
                .font(type_::SECTION)
                .color(t.ink_1),
        )
        .child(el().grow(1.))
        .child(
            text(language::desktop(
                "Percent used · resets in local time",
                "Porcentaje usado · renovación en hora local",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    let usage_section = col()
        .key(format!("{key}-usage"))
        .w_full()
        .gap(8.)
        .child(usage_head)
        .child(account_usage_card(s, theme, account));

    // 2. Account section: sign-in state + actions, ID, Sign-in folder, Enabled.
    let mut facts: Vec<El> = Vec::new();
    let (kind, id, instance) = (
        account.kind.clone(),
        account.id.clone(),
        account.instance_id.clone(),
    );

    // Signed in as / Sign in
    let mut signed_in_desc_parts: Vec<String> = Vec::new();
    if let Some(ws) = &account.workspace_name {
        signed_in_desc_parts.push(ws.clone());
    }
    if account.kind == "chatgpt" && account.signed_in.unwrap_or(false) && account.codex_verified {
        signed_in_desc_parts.push(message("settings.providers.codexVerified").to_string());
    }
    let signed_in_desc =
        (!signed_in_desc_parts.is_empty()).then(|| signed_in_desc_parts.join(" · "));
    let identity_right = row()
        .items_center()
        .gap(10.)
        .children(account.email.as_ref().map(|email| {
            text(email.clone())
                .font(type_::UI)
                .color(t.ink_1)
                .truncate()
        }))
        .children(
            (account.email.is_none() && account.signed_in == Some(false)).then(|| {
                field::status_dot(
                    field::Status::Warn,
                    language::desktop("Signed out", "Sin sesión"),
                    t,
                )
            }),
        )
        .children(
            (account.email.is_none() && account.signed_in == Some(true)).then(|| {
                field::status_dot(
                    field::Status::Ok,
                    language::desktop("Signed in", "Sesión iniciada"),
                    t,
                )
            }),
        )
        .child(login_buttons(s, theme, account));
    facts.push(fact_row(
        &format!("{key}-signed-in"),
        language::desktop("Signed in as", "Sesión"),
        signed_in_desc.as_deref(),
        identity_right,
        t,
    ));

    // Pending code-paste flow, if active.
    if ui.accounts.login.as_deref() == Some(instance.as_str()) {
        facts.push(
            row()
                .w_full()
                .px(16.)
                .py(10.)
                .child(login_code_row(s, theme, account)),
        );
    }

    // ID (copyable mono)
    let id_copy = account.instance_id.clone();
    let copy_label = language::tr(language::desktop("Copy ID", "Copiar ID"));
    facts.push(fact_row(
        &format!("{key}-id"),
        "ID",
        None,
        row()
            .items_center()
            .gap(6.)
            .child(
                text(account.instance_id.clone())
                    .font(type_::CODE_UI)
                    .color(t.ink_2),
            )
            .child(
                button(
                    row().size(24., 24.).center(),
                    &format!("{key}-copy-id"),
                    &copy_label,
                    t,
                )
                .on_press_tx(move |_: &mut State, tx: &mut rune::Tx| tx.copy(id_copy.clone()))
                .child(icon(&icons::COPY, 13.).color(t.ink_3)),
            ),
        t,
    ));

    // Sign-in folder (copyable mono, when present)
    if let Some(folder) = &account.home_path {
        let shown = shorten_home(folder);
        let folder_copy = folder.clone();
        let copy_folder = language::tr(language::desktop("Copy folder", "Copiar carpeta"));
        facts.push(fact_row(
            &format!("{key}-folder"),
            language::desktop("Sign-in folder", "Carpeta de sesión"),
            None,
            row()
                .items_center()
                .gap(6.)
                .min_w(0.)
                .child(text(shown).font(type_::CODE_UI).color(t.ink_2).truncate())
                .child(
                    button(
                        row().size(24., 24.).center(),
                        &format!("{key}-copy-folder"),
                        &copy_folder,
                        t,
                    )
                    .on_press_tx(move |_: &mut State, tx: &mut rune::Tx| {
                        tx.copy(folder_copy.clone())
                    })
                    .child(icon(&icons::COPY, 13.).color(t.ink_3)),
                ),
            t,
        ));
    }

    // Enabled toggle
    let enabled = account.enabled && account.disabled_reason.is_none();
    let (kind_toggle, id_toggle) = (kind.clone(), id.clone());
    let next_enabled = !account.enabled;
    let enabled_label = language::desktop("Enabled", "Activada");
    let mut toggle = rune_kit::Switch::new(enabled)
        .hide_label()
        .label(enabled_label.to_string())
        .on_toggle(move |s: &mut State| {
            s.source
                .server_mut()
                .toggle_provider_account(&kind_toggle, &id_toggle, next_enabled);
        });
    if account.disabled_reason.is_some() {
        toggle = toggle.disabled(true);
    }
    let enabled_desc = account.disabled_reason.as_deref().unwrap_or_else(|| {
        language::desktop(
            "Available in the model picker and for delegated tasks",
            "Disponible en el selector de modelos y para tareas delegadas",
        )
    });
    facts.push(fact_row(
        &format!("{key}-enabled"),
        enabled_label,
        Some(enabled_desc),
        toggle.build(&moxen_ui::kit::kit(theme)),
        t,
    ));

    let account_section = field::group(
        "account-facts",
        Some(language::desktop("Account", "Cuenta")),
        None,
        facts,
        theme,
    );

    vec![usage_section, account_section]
}

/// The bottom removal row for an account page, matching `E-nav-v3`: a quiet
/// destructive button with an inline second-click confirmation and an
/// explanatory sentence beside it.
pub(super) fn account_remove_row(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let t = theme.palette();
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    let armed = s.settings.accounts.confirm_remove.as_deref() == Some(account.instance_id.as_str());
    let provider_page = format!("provider:{}", account.kind);
    let provider_name = super::nav_label(&provider_page);
    let note = if language::spanish() {
        format!(
            "Cierra la sesión de {} en Moxen. Las demás cuentas de {provider_name} siguen funcionando.",
            account.label
        )
    } else {
        format!(
            "Signs {} out of Moxen. Other {provider_name} accounts keep running.",
            account.label
        )
    };
    let mut bar = row()
        .key(format!("{key}-remove-row"))
        .w_full()
        .items_center()
        .gap(12.)
        .px(4.)
        .pt(6.);
    if armed {
        let (kind, id) = (account.kind.clone(), account.id.clone());
        let confirm = language::tr(language::desktop(
            "Confirm removal",
            "Confirmar eliminación",
        ));
        bar = bar
            .child(
                button(
                    row().h(28.).px(12.).items_center(),
                    &format!("{key}-remove-confirm"),
                    &confirm,
                    t,
                )
                .radius(radius::SM)
                .fill(t.state_fail)
                .hover_fill(t.state_fail.alpha(0.84))
                .on_press(move |s: &mut State| {
                    s.source.server_mut().remove_provider_account(&kind, &id);
                    s.settings.accounts.confirm_remove = None;
                    s.settings.collect(s.source.server_mut());
                    s.settings.open_page(s.source.server_mut(), "providers");
                })
                .child(text(confirm).font(type_::UI_MEDIUM).color(t.ink_inverse)),
            )
            .child(
                field::secondary_button(
                    &format!("{key}-remove-cancel"),
                    language::desktop("Cancel", "Cancelar"),
                    theme,
                )
                .on_press(|s: &mut State| s.settings.accounts.confirm_remove = None),
            );
    } else {
        let instance = account.instance_id.clone();
        let remove = language::tr(language::desktop("Remove account…", "Eliminar cuenta…"));
        bar = bar.child(
            button(
                row().h(28.).px(12.).items_center(),
                &format!("{key}-remove"),
                &remove,
                t,
            )
            .radius(radius::SM)
            .border(1., t.line_2)
            .on_press(move |s: &mut State| {
                s.settings.accounts.confirm_remove = Some(instance.clone());
            })
            .child(text(remove).font(type_::UI_MEDIUM).color(t.state_fail)),
        );
    }
    bar.child(
        text(note)
            .font(type_::SMALL)
            .color(t.ink_3)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    )
}

fn account_usage_card(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let t = theme.palette();
    let source = s.source.server();
    let limits = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let provider = provider_limits(limits.as_deref(), catalog.as_deref(), &account.instance_id);
    let groups = provider
        .as_ref()
        .map(|provider| plan_usage_groups(&provider.windows))
        .unwrap_or_default();
    let credits = provider.as_ref().and_then(|provider| provider.credits);
    let body = if !groups.is_empty() || credits.is_some() {
        let big = rune::TextStyle::new(24., 600.).lh(30.).features("'tnum' 1");
        let mut stack = col().w_full();
        for (group_idx, group) in groups.into_iter().enumerate() {
            if group_idx > 0 {
                stack = stack.child(el().w_full().h(1.).fill(t.line_1));
            }
            if let Some(title) = group.title {
                stack = stack.child(
                    row()
                        .key(format!("account-usage-group-{group_idx}"))
                        .w_full()
                        .px(18.)
                        .pt(12.)
                        .pb(2.)
                        .child(text(title).font(type_::SMALL).color(t.ink_3)),
                );
            }
            let mut cols = row().w_full();
            for (at, usage_row) in group.rows.into_iter().enumerate() {
                if at > 0 {
                    cols = cols.child(el().w(1.).h_full().fill(t.line_1));
                }
                let frac = (usage_row.used_percent.clamp(0., 100.) / 100.) as f32;
                let (bar, ink) = if usage_row.used_percent >= 100. {
                    (t.state_fail, t.state_fail_ink)
                } else if usage_row.used_percent >= 80. {
                    (t.state_wait, t.state_wait_ink)
                } else {
                    (t.ink_2, t.ink_1)
                };
                let used_word = language::tr(language::desktop("used", "usado"));
                let mut tile = col()
                    .grow(1.)
                    .min_w(0.)
                    .px(18.)
                    .py(14.)
                    .gap(8.)
                    .child(
                        text(usage_row.label.clone())
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    )
                    .child(
                        row()
                            .items_end()
                            .gap(6.)
                            .child(
                                text(format!("{}%", usage_row.used_percent.round()))
                                    .font(big)
                                    .color(ink),
                            )
                            .child(text(used_word).font(type_::SMALL).color(t.ink_3).pb(3.)),
                    )
                    .child(
                        row()
                            .w_full()
                            .h(5.)
                            .radius(radius::FULL)
                            .fill(t.overlay_pressed)
                            .children((frac > 0.).then(|| {
                                el().h(5.)
                                    .grow(frac.max(0.02))
                                    .radius(radius::FULL)
                                    .fill(bar)
                            }))
                            .children((frac < 1.).then(|| el().h(5.).grow((1. - frac).max(0.)))),
                    );
                if let Some(reset) = usage_row.resets_at.as_deref() {
                    tile = tile.child(
                        text(reset_sentence(reset))
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    );
                }
                cols = cols.child(tile);
            }
            stack = stack.child(cols);
        }
        if let Some(credits) = credits {
            stack = stack.child(el().w_full().h(1.).fill(t.line_1)).child(
                row()
                    .key("account-usage-credits")
                    .w_full()
                    .px(18.)
                    .py(11.)
                    .items_center()
                    .child(
                        text(message("side.remaining_credits_9c4e"))
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .grow(1.),
                    )
                    .child(
                        text(format_credits(credits))
                            .font(type_::UI.features("'tnum' 1"))
                            .color(t.ink_1),
                    ),
            );
        }
        stack
    } else if account.signed_in == Some(false) {
        let (kind, id) = (account.kind.clone(), account.id.clone());
        let again = language::tr(language::desktop("Sign in again", "Iniciar sesión"));
        row()
            .w_full()
            .px(16.)
            .py(14.)
            .items_center()
            .gap(12.)
            .child(field::status_dot(
                field::Status::Warn,
                language::desktop(
                    "Signed out — sign in to see usage windows",
                    "Sin sesión — inicia sesión para ver las cuotas",
                ),
                t,
            ))
            .child(el().grow(1.))
            .child(
                field::secondary_button("account-usage-signin", &again, theme)
                    .on_press(move |s: &mut State| start_login(s, &kind, &id)),
            )
    } else {
        let reason = provider
            .and_then(|p| p.unavailable.clone())
            .unwrap_or_else(|| {
                language::tr(language::desktop(
                    "No usage reading yet",
                    "Sin lectura de uso todavía",
                ))
                .to_string()
            });
        row()
            .w_full()
            .px(16.)
            .py(14.)
            .child(text(reason).font(type_::SMALL).color(t.ink_3))
    };
    col()
        .w_full()
        .radius(radius::LG)
        .fill(t.surface_raised)
        .border(1., t.line_1)
        .child(body)
}

fn fact_row(
    key: &str,
    label: &str,
    description: Option<&str>,
    control: El,
    t: moxen_ui::Palette,
) -> El {
    let words = col()
        .min_w(0.)
        .gap(2.)
        .child(text(label).font(type_::UI_MEDIUM).color(t.ink_1))
        .children(description.map(|d| text(d).font(type_::SMALL).color(t.ink_3).wrap()));
    row()
        .key(key)
        .w_full()
        .px(16.)
        .py(11.)
        .min_h(46.)
        .gap(16.)
        .items_center()
        .child(words)
        .child(el().grow(1.))
        .child(control)
}

fn shorten_home(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Some(rest) = path.strip_prefix(&home)
        && (rest.is_empty() || rest.starts_with('/'))
    {
        return format!("~{rest}");
    }
    path.to_string()
}

fn reset_sentence(iso: &str) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    let Ok(at) = iso.trim().parse::<Timestamp>() else {
        return String::new();
    };
    let zone = TimeZone::system();
    let local = at.to_zoned(zone.clone());
    let today = Timestamp::now().to_zoned(zone).date() == local.date();
    if language::spanish() {
        if today {
            format!("Se renueva hoy a las {}", local.strftime("%H:%M"))
        } else {
            format!("Se renueva el {}", local.strftime("%a %H:%M"))
        }
    } else if today {
        format!("Resets today at {}", local.strftime("%H:%M"))
    } else {
        format!("Resets {}", local.strftime("%A at %H:%M"))
    }
}

/// Sign in / Sign out / Pair Codex buttons for the Account page.
fn login_buttons(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let _ = s;
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    let (kind, id) = (account.kind.clone(), account.id.clone());
    let mut flow = row().items_center().gap(6.);
    let sign_in_label = match kind.as_str() {
        "chatgpt" => Some("settings.providers.signInChatGpt"),
        "claude" | "antigravity" => Some("settings.providers.signIn"),
        _ => None,
    };
    if let Some(msg_key) = sign_in_label {
        let (k, i) = (kind.clone(), id.clone());
        let label = if account.signed_in == Some(true) {
            language::desktop("Re-authenticate", "Volver a iniciar")
        } else {
            message(msg_key)
        };
        flow = flow.child(
            field::secondary_button(&format!("{key}-signin"), label, theme)
                .on_press(move |s: &mut State| start_login(s, &k, &i)),
        );
    }
    if kind == "chatgpt" && account.signed_in.unwrap_or(false) {
        let id_out = id.clone();
        flow = flow.child(
            field::secondary_button(
                &format!("{key}-signout"),
                message("settings.providers.signOut"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source.server_mut().logout_chatgpt(&id_out);
                s.settings.collect(s.source.server_mut());
            }),
        );
        if !account.codex_verified {
            let id_pair = id.clone();
            flow = flow.child(
                field::secondary_button(
                    &format!("{key}-pair"),
                    message("settings.providers.pairCodex"),
                    theme,
                )
                .on_press(move |s: &mut State| {
                    s.source.server_mut().pair_chatgpt_codex(&id_pair, false);
                    s.settings.collect(s.source.server_mut());
                }),
            );
        }
    }
    flow
}

fn login_code_row(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let t = theme.palette();
    let instance = account.instance_id.clone();
    let key = format!("account-{}", instance.replace(['/', '.'], "-"));
    let code = s
        .settings
        .accounts
        .codes
        .get(&instance)
        .cloned()
        .unwrap_or_default();
    let instance_edit = instance.clone();
    let instance_submit = instance.clone();
    let instance_cancel = instance.clone();
    row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(
            text_input(&code, type_::CODE_UI)
                .key(format!("{key}-code"))
                .grow(1.)
                .h(28.)
                .single_line()
                .label(message("settings.providers.pasteCodePlaceholder"))
                .placeholder(message("settings.providers.pasteCodePlaceholder"), t.ink_3)
                .caret(t.ink_1, t.accent_soft)
                .fill(t.surface_sunk)
                .radius(radius::SM)
                .border(1., t.line_2)
                .on_edit(move |s: &mut State| {
                    s.settings
                        .accounts
                        .codes
                        .entry(instance_edit.clone())
                        .or_default()
                })
                .on_submit(move |s: &mut State, _: &mut rune::Tx| {
                    submit_login_code(s, &instance_submit);
                }),
        )
        .child(
            field::secondary_button(
                &format!("{key}-cancel-login"),
                message("settings.providers.cancelLogin"),
                theme,
            )
            .on_press(move |s: &mut State| {
                if let Some(pending) = s.source.server_mut().pending_account_login() {
                    s.source
                        .server_mut()
                        .cancel_account_login(&pending.session_id);
                }
                if s.settings.accounts.login.as_deref() == Some(instance_cancel.as_str()) {
                    s.settings.accounts.login = None;
                }
            }),
        )
}

fn submit_login_code(s: &mut State, instance: &str) {
    let Some(code) = s
        .settings
        .accounts
        .codes
        .get(instance)
        .map(|edit| edit.text.trim().to_string())
    else {
        return;
    };
    if code.is_empty() {
        return;
    }
    if let Some(pending) = s.source.server_mut().pending_account_login() {
        s.source.server_mut().submit_account_login_code(
            &pending.session_id,
            &pending.kind,
            &pending.id,
            &code,
        );
    }
    if s.settings.accounts.login.as_deref() == Some(instance) {
        s.settings.accounts.login = None;
    }
    s.settings.collect(s.source.server_mut());
}

/// Whether the table says a provider is on: the switch that adds it to Moxen
/// (`providers.opencode.enabled`, `providers.vibe.enabled`), which the TUI's
/// own overview reads the same way.
fn provider_enabled(snapshot: &Snapshot, page: &str) -> bool {
    let kind = page.strip_prefix("provider:").unwrap_or(page);
    snapshot
        .find(&format!("providers.{kind}.enabled"))
        .is_some_and(|view| view.value == moxen_agent_data::settings::SettingValue::Flag(true))
}

/// One provider that runs as a single sign-in rather than an account: its
/// name, what it is, its plan usage, and the way to its page.
fn single_provider_row(
    s: &State,
    theme: Theme,
    page: &str,
    instance: &str,
    mark: &str,
    tile: bool,
) -> El {
    let t = theme.palette();
    let key = format!("provider-row-{}", mark);
    // The client signs in once for itself: the row says who manages the
    // sign-in, in the same columns as the account rows above it.
    let name = super::nav_label(page);
    let managed = if language::spanish() {
        format!("Gestionado por {name}")
    } else {
        format!("Managed by {name}")
    };
    let default = language::tr(language::desktop("Default", "Predeterminada")).to_string();
    let mut top = row().items_center().gap(6.).child(
        text(if tile {
            name.to_string()
        } else {
            default.clone()
        })
        .font(type_::UI_MEDIUM)
        .color(t.ink_1)
        .shrink()
        .truncate(),
    );
    let mut second = row().min_w(0.).items_center().gap(6.);
    if tile {
        second = second.child(text(default).font(type_::SMALL).color(t.ink_2));
        if mark == "opencode" {
            second = second.child(plan_tag("Go", t));
        }
        second = second.child(
            text(format!("· {managed}"))
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate(),
        );
    } else {
        if mark == "opencode" {
            top = top.child(plan_tag("Go", t));
        }
        second = second.child(text(managed).font(type_::SMALL).color(t.ink_3).truncate());
    }
    let words = col().gap(2.).min_w(0.).child(top).child(second);
    let left_w = if tile {
        IDENTITY_OVERVIEW
    } else {
        IDENTITY_PAGE
    };
    let left = row()
        .w(left_w)
        .min_w(left_w)
        .max_w(left_w)
        .items_start()
        .gap(10.)
        .children(tile.then(|| provider_tile(mark, t)))
        .child(words);
    let page_key = page.to_string();
    let open = button(
        row().size(24., 24.).center().radius(radius::SM),
        &format!("{key}-open"),
        &format!("Settings of {}", super::nav_label(page)),
        t,
    )
    .on_press(move |s: &mut State| {
        s.settings
            .open_page(s.source.server_mut(), page_key.as_str())
    })
    .child(icon(&icons::RIGHT, 12.).color(t.ink_3));
    col().key(&key).w_full().child(
        row()
            .w_full()
            .items_start()
            .gap(16.)
            .px(16.)
            .py(14.)
            .child(left)
            .child(usage_cells(
                s.source.server(),
                theme,
                instance,
                &page_columns(s.source.server(), tile, mark),
            ))
            .child(open),
    )
}

pub(super) fn provider_tile(kind: &str, t: moxen_ui::Palette) -> El {
    if let Some(mark) = moxen_ui::marks::mark(kind) {
        return el()
            .size(18., 18.)
            .center()
            .child(rune::icon(mark, 17.).color(moxen_ui::marks::color(kind, t)));
    }
    let color = match kind {
        "chatgpt" => t.provider_codex,
        _ => t.ink_3,
    };
    let mono = moxen_ui::marks::monogram(kind).unwrap_or(kind);
    el().size(18., 18.)
        .center()
        .radius(5.)
        .fill(color)
        .child(text(mono).font(type_::MICRO).color(t.surface_canvas))
}

pub(super) fn plan_tag(plan: &str, t: moxen_ui::Palette) -> El {
    row()
        .px(5.)
        .radius(radius::XS)
        .border(1., t.line_2)
        .child(text(plan).font(type_::MICRO).color(t.ink_2))
}

/// The usage columns every account row shares, in the order the header
/// names them: a window lands in the column of its kind.
/// Columns are a third of the cells area each, however many a page shows,
/// so a page with two lines up with one with three.
const USAGE_COLUMN_SLOTS: f32 = 3.;

const USAGE_COLUMNS: [(&str, &str, &str); 3] = [
    ("session", "Session", "Sesión"),
    ("weekly", "Weekly", "Semanal"),
    ("monthly", "Monthly", "Mensual"),
];

/// The usage columns the given accounts fill, in the header's order: a page
/// draws no column every one of its accounts would leave blank.
pub(super) fn used_columns(source: &dyn ThreadSource, instances: &[String]) -> Vec<&'static str> {
    let limits = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut kinds: Vec<String> = vec![];
    for instance in instances {
        if let Some(provider) = provider_limits(limits.as_deref(), catalog.as_deref(), instance) {
            kinds.extend(provider.windows.iter().map(|window| window.kind.clone()));
        }
    }
    let known = |kind: &str| USAGE_COLUMNS.iter().any(|(k, ..)| *k == kind);
    USAGE_COLUMNS
        .iter()
        .map(|(kind, ..)| *kind)
        .filter(|kind| {
            kinds.iter().any(|k| k == kind)
                || (*kind == "session" && kinds.iter().any(|k| !known(k)))
        })
        .collect()
}

/// The columns a page's account rows share: on the overview every account
/// and single sign-in; on a provider's page that provider's accounts.
fn page_columns(source: &dyn ThreadSource, overview: bool, kind: &str) -> Vec<&'static str> {
    let mut instances: Vec<String> = account_list(source)
        .into_iter()
        .filter(|a| overview || a.kind == kind)
        .map(|a| a.instance_id)
        .collect();
    for (page, instance, _) in SINGLE_PROVIDERS {
        if overview || page.strip_prefix("provider:") == Some(kind) {
            instances.push(instance.to_string());
        }
    }
    used_columns(source, &instances)
}

/// The header over account rows: the usage columns' names, lined up with
/// the cells under them, past an identity column `identity` wide.
pub(super) fn usage_header(theme: Theme, identity: f32, columns: &[&str]) -> El {
    let t = theme.palette();
    if columns.is_empty() {
        return el();
    }
    let head = row()
        .key("usage-header")
        .w_full()
        .h(32.)
        .px(16.)
        .gap(16.)
        .items_center()
        .child(el().w(identity).min_w(identity));
    let mut cells = row().grow(1.).min_w(0.);
    for (_, en, es) in USAGE_COLUMNS.iter().filter(|(k, ..)| columns.contains(k)) {
        cells = cells.child(
            row().w_frac(1. / USAGE_COLUMN_SLOTS).pr(16.).child(
                text(language::desktop(en, es))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            ),
        );
    }
    head.child(cells).child(el().w(24.).min_w(24.))
}

/// An account's usage in the shared columns: one line of cells per quota
/// pool (Antigravity's Gemini and Claude & GPT each get a captioned line),
/// each cell the percent used, when it resets, and a thin bar.
fn usage_windows(source: &dyn ThreadSource, theme: Theme, instance: &str) -> El {
    let all: Vec<&str> = USAGE_COLUMNS.iter().map(|(k, ..)| *k).collect();
    usage_cells(source, theme, instance, &all)
}

/// [`usage_windows`] drawing only `columns`.
fn usage_cells(source: &dyn ThreadSource, theme: Theme, instance: &str, columns: &[&str]) -> El {
    let t = theme.palette();
    let limits: Option<std::sync::Arc<moxen_agent_data::usage::LimitsData>> = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut out = col().grow(1.).min_w(0.).gap(10.);
    let Some(provider) = provider_limits(limits.as_deref(), catalog.as_deref(), instance) else {
        return out;
    };
    let kind_of = |id: &str| {
        provider
            .windows
            .iter()
            .find(|window| window.id == id)
            .map(|window| window.kind.clone())
            .unwrap_or_default()
    };
    for group in plan_usage_groups(&provider.windows) {
        let mut line = col().w_full().gap(4.);
        if let Some(title) = &group.title {
            line = line.child(text(title.clone()).font(type_::SMALL).color(t.ink_2));
        }
        let mut cells = row().w_full().items_start();
        for (kind, ..) in USAGE_COLUMNS.iter().filter(|(k, ..)| columns.contains(k)) {
            let kind = *kind;
            let found = group.rows.iter().find(|usage_row| {
                let own = kind_of(&usage_row.id);
                own == kind || (kind == "session" && !USAGE_COLUMNS.iter().any(|(k, ..)| *k == own))
            });
            let cell = match found {
                None => col().child(text("—").font(type_::SMALL).color(t.ink_disabled)),
                Some(usage_row) => {
                    let used = usage_row.used_percent;
                    // The mockup's thresholds: amber from 80%, red when spent.
                    let (bar, ink) = if used >= 100. {
                        (t.state_fail, t.state_fail_ink)
                    } else if used >= 80. {
                        (t.state_wait, t.state_wait_ink)
                    } else {
                        (t.ink_2, t.ink_1)
                    };
                    let fraction = (used.clamp(0., 100.) / 100.) as f32;
                    col()
                        .w_full()
                        .gap(5.)
                        .child(
                            row()
                                .w_full()
                                .gap(6.)
                                .items_center()
                                .child(
                                    text(format!("{}%", used.round()))
                                        .font(type_::UI_MEDIUM.features("'tnum' 1"))
                                        .color(ink),
                                )
                                .children(usage_row.resets_at.as_deref().map(|reset| {
                                    text(reset_short(reset))
                                        .font(type_::SMALL.features("'tnum' 1"))
                                        .color(t.ink_3)
                                        .min_w(0.)
                                        .truncate()
                                })),
                        )
                        .child(
                            row()
                                .w_full()
                                .h(3.)
                                .radius(radius::FULL)
                                .fill(t.overlay_pressed)
                                .children((used > 0.).then(|| {
                                    el().h(3.)
                                        .w_frac(fraction.max(0.02))
                                        .radius(radius::FULL)
                                        .fill(bar)
                                })),
                        )
                }
            };
            cells = cells.child(cell.w_frac(1. / USAGE_COLUMN_SLOTS).min_w(0.).pr(16.));
        }
        out = out.child(line.child(cells));
    }
    if let Some(credits) = provider.credits {
        out = out.child(
            text(format!(
                "{} {}",
                language::desktop("Credits", "Créditos"),
                format_credits(credits)
            ))
            .font(type_::SMALL)
            .color(t.ink_2),
        );
    }
    if let Some(reason) = &provider.unavailable {
        out = out.child(text(reason.clone()).font(type_::SMALL).color(t.ink_3));
    }
    out
}

/// A reset as a bare local clock, for a cell under a header that already
/// says "resets": "14:30" today, "Thu 11:19" on a later day.
fn reset_short(iso: &str) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    let Ok(at) = iso.trim().parse::<Timestamp>() else {
        return String::new();
    };
    let zone = TimeZone::system();
    let local = at.to_zoned(zone.clone());
    let today = Timestamp::now().to_zoned(zone).date() == local.date();
    local
        .strftime(if today { "%H:%M" } else { "%a %H:%M" })
        .to_string()
}
