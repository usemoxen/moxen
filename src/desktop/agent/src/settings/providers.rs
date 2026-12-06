//! The providers overview and the per-provider pages: accounts with their
//! plan usage, the in-app sign-in and code paste, the ChatGPT/Codex companion
//! pairing, add-account, and the provider update lines.

use std::collections::HashMap;

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{ProviderAccountSummary, Snapshot, UpdateState},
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

/// The account flows the providers pages run: an add form, a login code
/// entry, and removal confirmation.
#[derive(Default)]
pub struct AccountsUi {
    /// The add-account form: (provider kind, id, label, locked to one kind).
    pub add: Option<(String, TextEdit, TextEdit, bool)>,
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
    let mut cards: Vec<El> = vec![];
    for kind in &kinds {
        let rows: Vec<El> = accounts
            .iter()
            .filter(|a| &a.kind == kind)
            .map(|a| account_row(s, theme, a, width, false))
            .collect();
        cards.push(provider_card(
            kind,
            &format!("provider:{kind}"),
            rows,
            theme,
        ));
    }
    for (page, instance, mark) in SINGLE_PROVIDERS {
        if provider_enabled(snapshot, page) {
            let row = single_provider_row(s, theme, page, instance, mark, false);
            cards.push(provider_card(mark, page, vec![row], theme));
        }
    }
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
                "Percent used · local time",
                "Porcentaje usado · hora local",
            ))
            .font(type_::SMALL)
            .color(t.ink_3),
        );
    let mut section = col().w_full().gap(10.).child(head).children(cards);
    if let Some(form) = add_form(s, theme, true) {
        section = section.child(form);
    }
    section = section.child(
        text(language::desktop(
            "Each provider runs its official client with the account's own sign-in.",
            "Cada proveedor ejecuta su cliente oficial con la sesión propia de la cuenta.",
        ))
        .font(type_::SMALL)
        .color(t.ink_3)
        .pl(4.),
    );
    vec![updates_strip(s, theme), section]
}

/// One provider's card: its identity column, then its rows split by hairlines.
fn provider_card(kind: &str, page: &str, rows: Vec<El>, theme: Theme) -> El {
    let t = theme.palette();
    let name = super::nav_label(page).to_string();
    let open = page.to_string();
    let identity = button(
        col().w(176.).min_w(176.).px(16.).py(14.).gap(4.),
        &format!("provider-card-{kind}-open"),
        &name,
        t,
    )
    .on_press(move |s: &mut State| s.settings.open_page(s.source.server_mut(), &open))
    .child(
        row()
            .items_center()
            .gap(10.)
            .child(provider_tile(kind, t))
            .child(
                text(name.clone())
                    .font(type_::UI_MEDIUM)
                    .color(t.ink_1)
                    .truncate(),
            ),
    );
    let mut list = col()
        .grow(1.)
        .min_w(0.)
        .border_sides([0., 0., 0., 1.], t.line_1);
    for (at, one) in rows.into_iter().enumerate() {
        if at > 0 {
            list = list.child(el().w_full().h(1.).fill(t.line_1));
        }
        list = list.child(one);
    }
    moxen_ui::tokens::Elevation::Raised.apply(
        row()
            .key(format!("provider-card-{kind}"))
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .child(identity)
            .child(list),
        theme,
    )
}

/// The updates strip at the top of the overview: how many updates there
/// are and for what, with Update all; a quiet line when everything is
/// current.
fn updates_strip(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let updates = s
        .source
        .server()
        .updates()
        .and_then(|arc| arc.as_ref().as_ref().ok().cloned());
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
    let (title, line) = if pending.is_empty() {
        (
            language::tr(language::desktop("Updates", "Actualizaciones")).to_string(),
            updates
                .as_ref()
                .map(UpdateState::line)
                .unwrap_or_else(|| message("settings.update.checking").to_string()),
        )
    } else {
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
        )
    };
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
                .fill(t.accent_soft)
                .child(icon(&icons::DOWNLOAD, 15.).color(t.accent_ink)),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(2.)
                .child(text(title).font(type_::UI_MEDIUM).color(t.ink_1))
                .child(text(line).font(type_::SMALL).color(t.ink_3).truncate()),
        );
    if !pending.is_empty() {
        strip = strip.child(
            field::secondary_button(
                "update-all",
                message("settings.providers.updateAllButton"),
                theme,
            )
            .on_press(|s: &mut State| {
                s.source.server_mut().update_all_providers();
                s.settings.collect(s.source.server_mut());
            }),
        );
    }
    moxen_ui::tokens::Elevation::Raised.apply(
        col()
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .child(strip),
        theme,
    )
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
    for account in &accounts {
        rows.push(account_block(s, theme, account, width));
    }
    if accounts.is_empty() && !ACCOUNT_KINDS.contains(&kind.as_str()) {
        return vec![];
    }
    if accounts.is_empty() {
        rows.push(
            row().px(16.).py(12.).child(
                text(message("settings.providers.empty"))
                    .font(type_::SMALL)
                    .color(theme.palette().ink_3),
            ),
        );
    }
    rows.push(add_link(theme, Some(kind.clone())));
    if let Some(form) = add_form(s, theme, false) {
        rows.push(form);
    }
    vec![field::group(
        &format!("provider-{}-accounts", kind),
        Some(message("settings.providers.accountsHeading")),
        Some(language::desktop(
            "Each provider runs its official client with the account's own sign-in.",
            "Cada proveedor ejecuta su cliente oficial con la sesión propia de la cuenta.",
        )),
        rows,
        theme,
    )]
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

/// Primary "+ Add account" button for the Providers overview header.
pub(super) fn add_header_button(theme: Theme) -> El {
    let t = theme.palette();
    let label = language::tr(language::desktop("Add account", "Añadir cuenta"));
    button(
        row().h(28.).px(12.).gap(5.).items_center(),
        "providers-account-add",
        &label,
        t,
    )
    .radius(radius::SM)
    .fill(t.ink_1)
    .hover_fill(t.ink_2)
    .on_press(|s: &mut State| {
        s.settings.accounts.add = Some((
            ACCOUNT_KINDS[0].to_string(),
            TextEdit::default(),
            TextEdit::default(),
            false,
        ));
    })
    .child(icon(&icons::PLUS, 12.).color(t.surface_canvas))
    .child(text(label).font(type_::UI_MEDIUM).color(t.surface_canvas))
}

pub(super) fn add_link(theme: Theme, kind: Option<String>) -> El {
    let t = theme.palette();
    let mut link = field::link_button(
        "providers-account-add",
        message("settings.providers.addTitle"),
        t,
    );
    link = link.on_press(move |s: &mut State| {
        let locked = kind.is_some();
        let kind = kind.clone().unwrap_or_else(|| ACCOUNT_KINDS[0].to_string());
        s.settings.accounts.add = Some((kind, TextEdit::default(), TextEdit::default(), locked));
    });
    link
}

fn add_form(s: &State, theme: Theme, boxed: bool) -> Option<El> {
    let t = theme.palette();
    let ui = &s.settings;
    let (kind, id, label, locked) = ui.accounts.add.clone()?;
    let kind_field = match kind.as_str() {
        "chatgpt" => "settings.providers.kindDesc.chatgpt",
        "antigravity" => "settings.providers.kindDesc.antigravity",
        _ => "settings.providers.kindDesc.claude",
    };
    let mut form = col().key("account-add").gap(10.).w_full().px(16.).py(14.);
    if !locked {
        let choices: Vec<(String, String)> = ACCOUNT_KINDS
            .iter()
            .map(|k| {
                (
                    (*k).to_string(),
                    super::nav_label(&format!("provider:{k}")).to_string(),
                )
            })
            .collect();
        form = form.child(
            row()
                .items_center()
                .gap(8.)
                .child(
                    text(language::tr(language::desktop("Provider", "Proveedor")))
                        .font(type_::SMALL)
                        .color(t.ink_2)
                        .w(160.)
                        .min_w(160.),
                )
                .child(field::segmented(
                    "account-add-kind",
                    "Provider",
                    &choices,
                    &kind,
                    t,
                    |s: &mut State, picked: &str| {
                        if let Some((k, _, _, _)) = s.settings.accounts.add.as_mut() {
                            *k = picked.to_string();
                        }
                    },
                )),
        );
    }
    let prefix = format!("{kind}/");
    form = form
        .child(text(message(kind_field)).font(type_::SMALL).color(t.ink_3))
        .child(labeled_field(
            "account-add-id",
            language::desktop("Account ID", "ID de cuenta"),
            Some(&prefix),
            &id,
            "work",
            t,
            AddField::Id,
        ))
        .child(labeled_field(
            "account-add-label",
            language::desktop("Display name", "Nombre"),
            None,
            &label,
            "Work",
            t,
            AddField::Label,
        ))
        .child(
            row()
                .gap(8.)
                .pt(2.)
                .child(
                    field::primary_button(
                        "account-add-save",
                        language::desktop("Add account", "Añadir cuenta"),
                        t,
                    )
                    .on_press(|s: &mut State| {
                        let Some((kind, id, label, _)) = s.settings.accounts.add.clone() else {
                            return;
                        };
                        if id.text.trim().is_empty() {
                            return;
                        }
                        let payload = serde_json::json!({
                            "kind": kind,
                            "id": id.text.trim(),
                            "label": label.text.trim(),
                        });
                        s.source.server_mut().save_provider_account(payload);
                        s.settings.accounts.add = None;
                        s.settings.collect(s.source.server_mut());
                    }),
                )
                .child(
                    field::secondary_button(
                        "account-add-cancel",
                        language::desktop("Cancel", "Cancelar"),
                        theme,
                    )
                    .on_press(|s: &mut State| s.settings.accounts.add = None),
                ),
        );
    if let Some(error) = ui.errors.get("account-add") {
        form = form.child(field::inline_notice("account-add-error", error, true, t));
    }
    if boxed {
        Some(
            moxen_ui::tokens::Elevation::Raised.apply(
                col()
                    .w_full()
                    .radius(radius::LG)
                    .fill(t.surface_raised)
                    .child(form),
                theme,
            ),
        )
    } else {
        Some(form)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddField {
    Id,
    Label,
}

fn labeled_field(
    key: &str,
    label: &str,
    prefix: Option<&str>,
    edit: &TextEdit,
    placeholder: &str,
    t: moxen_ui::Palette,
    field: AddField,
) -> El {
    let input = text_input(edit, type_::UI)
        .key(key)
        .grow(1.)
        .h(26.)
        .single_line()
        .label(label)
        .placeholder(placeholder, t.ink_3)
        .caret(t.ink_1, t.accent_soft)
        .on_edit(move |s: &mut State| {
            let form = s.settings.accounts.add.get_or_insert_with(|| {
                (
                    ACCOUNT_KINDS[0].to_string(),
                    TextEdit::default(),
                    TextEdit::default(),
                    false,
                )
            });
            match field {
                AddField::Id => &mut form.1,
                AddField::Label => &mut form.2,
            }
        });
    let box_el = row()
        .grow(1.)
        .h(28.)
        .px(8.)
        .gap(2.)
        .items_center()
        .fill(t.surface_sunk)
        .radius(radius::SM)
        .border(1., t.line_2)
        .children(prefix.map(|p| text(p).font(type_::CODE_UI).color(t.ink_3)))
        .child(input);
    row()
        .items_center()
        .gap(8.)
        .child(
            text(label)
                .font(type_::SMALL)
                .color(t.ink_2)
                .w(160.)
                .min_w(160.),
        )
        .child(box_el)
}

/// One account: the header (who, which plan, in use or a switch), the plan
/// usage bars, and its actions.
pub(super) fn account_block(
    s: &State,
    theme: Theme,
    account: &ProviderAccountSummary,
    width: f32,
) -> El {
    account_row(s, theme, account, width, true)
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
    let mut name_line = row().w_full().min_w(0.).items_center().gap(6.).child(
        text(account.label.clone())
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .shrink()
            .truncate(),
    );
    if let Some(plan) = &account.plan_type {
        name_line = name_line.child(plan_tag(plan, t));
    }
    let mut name_col = col().grow(1.).min_w(0.).gap(2.).child(name_line);
    if let Some(email) = account.email.as_ref().filter(|e| **e != account.label) {
        name_col = name_col.child(
            text(email.clone())
                .w_full()
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate(),
        );
    }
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
    let left_w = if tile { 220. } else { 172. };
    let left = row()
        .w(left_w)
        .min_w(left_w)
        .max_w(left_w)
        .items_center()
        .gap(10.)
        .children(tile.then(|| provider_tile(&account.kind, t)))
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
        usage_windows(s.source.server(), theme, &account.instance_id)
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
            .items_center()
            .gap(16.)
            .px(16.)
            .py(12.)
            .min_h(56.)
            .child(left)
            .child(centre)
            .child(actions),
    )
}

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
                "Percent used · local time",
                "Porcentaje usado · hora local",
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
    moxen_ui::tokens::Elevation::Raised.apply(
        col()
            .w_full()
            .radius(radius::LG)
            .fill(t.surface_raised)
            .child(body),
        theme,
    )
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
    // In a provider card the identity column already names it: the row
    // says only who manages the sign-in.
    let mut words = col().gap(2.).min_w(0.);
    if tile {
        words = words.child(text(name).font(type_::UI_MEDIUM).color(t.ink_1).truncate());
        words = words.child(text(managed).font(type_::SMALL).color(t.ink_3).truncate());
    } else {
        words = words.child(
            text(managed)
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .truncate(),
        );
    }
    let left = row()
        .w(if tile { 220. } else { 160. })
        .min_w(if tile { 220. } else { 160. })
        .items_center()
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
            .items_center()
            .gap(16.)
            .px(16.)
            .py(12.)
            .min_h(56.)
            .child(left)
            .child(usage_windows(s.source.server(), theme, instance))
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
        .px(6.)
        .py(1.)
        .radius(radius::FULL)
        .fill(t.accent_soft)
        .child(text(plan).font(type_::MICRO).color(t.accent_ink))
}

/// The usage windows an account row carries in its centre, stacked as the
/// providers mockup draws them: the window's name, a fixed-width meter, the
/// share used and the local time it resets ("resets 14:30", "resets Mon
/// 09:00"). A provider that reports no windows says so in their place.
fn usage_windows(source: &dyn ThreadSource, theme: Theme, instance: &str) -> El {
    let t = theme.palette();
    let limits: Option<std::sync::Arc<moxen_agent_data::usage::LimitsData>> = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let mut out = col().grow(1.).min_w(0.).gap(6.);
    let Some(provider) = provider_limits(limits.as_deref(), catalog.as_deref(), instance) else {
        return out;
    };
    const TRACK: f32 = 120.;
    for (group_idx, group) in plan_usage_groups(&provider.windows).into_iter().enumerate() {
        if let Some(title) = group.title {
            out = out.child(
                text(title)
                    .font(type_::MICRO)
                    .color(t.ink_3)
                    .pt(if group_idx > 0 { 4. } else { 0. }),
            );
        }
        for usage_row in &group.rows {
            let percent = (usage_row.used_percent.clamp(0., 100.) / 100.) as f32;
            // The mockup's thresholds: amber from 80%, red when spent.
            let (bar, ink) = if usage_row.used_percent >= 100. {
                (t.state_fail, t.state_fail_ink)
            } else if usage_row.used_percent >= 80. {
                (t.state_wait, t.state_wait_ink)
            } else {
                (t.ink_2, t.ink_1)
            };
            out = out.child(
                row()
                    .items_center()
                    .gap(12.)
                    .child(
                        text(usage_row.label.clone())
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .w(84.)
                            .min_w(84.)
                            .truncate(),
                    )
                    .child(
                        row()
                            .w(TRACK)
                            .min_w(TRACK)
                            .h(4.)
                            .radius(radius::FULL)
                            .fill(t.overlay_pressed)
                            .child(
                                el().h(4.)
                                    .w((TRACK * percent).max(3.))
                                    .radius(radius::FULL)
                                    .fill(bar),
                            ),
                    )
                    .child(
                        text(format!("{}%", usage_row.used_percent.round()))
                            .font(type_::UI)
                            .color(ink)
                            .w(40.)
                            .min_w(40.)
                            .align(rune::Align::End),
                    )
                    .children(usage_row.resets_at.as_deref().map(|reset| {
                        text(reset_clock(reset))
                            .font(type_::SMALL)
                            .color(t.ink_3)
                            .nowrap()
                    })),
            );
        }
    }
    if let Some(credits) = provider.credits {
        out = out.child(
            row()
                .items_center()
                .gap(12.)
                .pt(2.)
                .child(
                    text(message("side.remaining_credits_9c4e"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                )
                .child(
                    text(format_credits(credits))
                        .font(type_::SMALL.features("'tnum' 1"))
                        .color(t.ink_2),
                ),
        );
    }
    if let Some(reason) = &provider.unavailable {
        out = out.child(text(reason.clone()).font(type_::SMALL).color(t.ink_3));
    }
    out
}

/// A reset as the local clock: "resets 14:30" today, "resets Mon 09:00"
/// on a later day.
fn reset_clock(iso: &str) -> String {
    use jiff::{Timestamp, tz::TimeZone};
    let Ok(at) = iso.trim().parse::<Timestamp>() else {
        return String::new();
    };
    let zone = TimeZone::system();
    let local = at.to_zoned(zone.clone());
    let today = Timestamp::now().to_zoned(zone).date() == local.date();
    let clock = local.strftime(if today { "%H:%M" } else { "%a %H:%M" });
    format!(
        "{} {clock}",
        language::tr(language::desktop("resets", "se renueva"))
    )
}
