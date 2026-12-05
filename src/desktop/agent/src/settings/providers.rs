//! The providers overview and the per-provider pages: accounts with their
//! plan usage, the in-app sign-in and code paste, the ChatGPT/Codex companion
//! pairing, add-account, and the provider update lines.

use std::collections::HashMap;

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::{ProviderAccountSummary, Snapshot, UpdateState},
    usage::{plan_usage_groups, provider_limits},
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
/// entry, and the per-account drafts.
#[derive(Default)]
pub struct AccountsUi {
    /// The add-account form: (provider kind, id, label).
    pub add: Option<(String, TextEdit, TextEdit)>,
    /// The pasted-login code entry, by account instance id.
    pub codes: HashMap<String, TextEdit>,
    /// The sign-in flow running, by account instance id.
    pub login: Option<String>,
    /// Which account's actions are expanded.
    pub open: Option<String>,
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
    section = section.children(add_form(s, theme));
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
    rows.extend(add_form(s, theme));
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

pub(super) fn add_link(theme: Theme, kind: Option<String>) -> El {
    let t = theme.palette();
    let mut link = field::link_button(
        "providers-account-add",
        message("settings.providers.addTitle"),
        t,
    );
    link = link.on_press(move |s: &mut State| {
        let kind = kind.clone().unwrap_or_else(|| ACCOUNT_KINDS[0].to_string());
        s.settings.accounts.add = Some((kind, TextEdit::default(), TextEdit::default()));
    });
    link
}

fn add_form(s: &State, theme: Theme) -> Vec<El> {
    let t = theme.palette();
    let ui = &s.settings;
    let Some((kind, id, label)) = ui.accounts.add.clone() else {
        return vec![];
    };
    let kind_field = match kind.as_str() {
        "chatgpt" => "settings.providers.kindDesc.chatgpt",
        "antigravity" => "settings.providers.kindDesc.antigravity",
        _ => "settings.providers.kindDesc.claude",
    };
    let mut form = col()
        .key("account-add")
        .gap(8.)
        .w_full()
        .px(16.)
        .py(12.)
        .child(text(message(kind_field)).font(type_::SMALL).color(t.ink_3))
        .child(labeled_field(
            "account-add-id",
            message("settings.providers.addId"),
            &id,
            "work",
            t,
            AddField::Id,
        ))
        .child(labeled_field(
            "account-add-label",
            message("settings.providers.addLabel"),
            &label,
            "Work",
            t,
            AddField::Label,
        ))
        .child(
            row()
                .gap(8.)
                .child(
                    field::primary_button(
                        "account-add-save",
                        language::desktop("Add account", "Añadir cuenta"),
                        t,
                    )
                    .on_press(|s: &mut State| {
                        let Some((kind, id, label)) = s.settings.accounts.add.clone() else {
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
    vec![form]
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddField {
    Id,
    Label,
}

fn labeled_field(
    key: &str,
    label: &str,
    edit: &TextEdit,
    placeholder: &str,
    t: moxen_ui::Palette,
    field: AddField,
) -> El {
    row()
        .items_center()
        .gap(8.)
        .child(
            text(label)
                .font(type_::SMALL)
                .color(t.ink_2)
                .w(200.)
                .min_w(200.),
        )
        .child(
            text_input(edit, type_::UI)
                .key(key)
                .grow(1.)
                .h(28.)
                .single_line()
                .label(label)
                .placeholder(placeholder, t.ink_3)
                .caret(t.ink_1, t.accent_soft)
                .fill(t.surface_sunk)
                .radius(radius::SM)
                .border_sides([1., 1., 1., 1.], t.line_2)
                .on_edit(move |s: &mut State| {
                    let form = s.settings.accounts.add.get_or_insert_with(|| {
                        (String::new(), TextEdit::default(), TextEdit::default())
                    });
                    match field {
                        AddField::Id => &mut form.1,
                        AddField::Label => &mut form.2,
                    }
                }),
        )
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
    width: f32,
    tile: bool,
) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    // The name column, as the providers mockup draws it: the account's
    // name and plan on one line, its email under it, and a status line
    // when it cannot run or is signing in.
    let mut name_line = row().items_center().gap(8.).child(
        text(account.label.clone())
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .truncate(),
    );
    if let Some(plan) = &account.plan_type {
        name_line = name_line.child(plan_tag(plan, t));
    }
    let mut name_col = col().gap(2.).min_w(0.).child(name_line);
    if let Some(email) = account.email.as_ref().filter(|e| **e != account.label) {
        name_col = name_col.child(
            text(email.clone())
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate(),
        );
    }
    if let Some(reason) = &account.disabled_reason {
        name_col = name_col.child(field::status_dot(field::Status::Fail, reason, t));
    } else if account.signed_in == Some(false) {
        name_col = name_col.child(field::status_dot(
            field::Status::Warn,
            message("settings.providers.notSignedIn"),
            t,
        ));
    } else if ui.accounts.login.as_deref() == Some(account.instance_id.as_str()) {
        name_col = name_col.child(
            text(message("settings.providers.signingIn"))
                .font(type_::SMALL)
                .color(t.state_wait_ink),
        );
    }
    let left = row()
        .w(if tile { 220. } else { 160. })
        .min_w(if tile { 220. } else { 160. })
        .items_center()
        .gap(10.)
        .children(tile.then(|| provider_tile(&account.kind, t)))
        .child(name_col);
    // The centre: the plan's meter and how long until it resets.
    let centre = usage_windows(s.source.server(), theme, &account.instance_id);
    // The actions: in-use mark (only where there is another account to
    // switch to) or switch, and the disclosure.
    let siblings = account_list(s.source.server())
        .iter()
        .filter(|a| a.kind == account.kind)
        .count();
    let mut actions = row().items_center().gap(8.);
    if account.enabled && account.disabled_reason.is_none() && siblings > 1 {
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
    } else if account.disabled_reason.is_none() && !account.enabled {
        let (kind, id) = (account.kind.clone(), account.id.clone());
        actions = actions.child(
            field::secondary_button(
                &format!("{key}-switch"),
                message("settings.providers.switchAccount"),
                theme,
            )
            .on_press(move |s: &mut State| {
                s.source
                    .server_mut()
                    .toggle_provider_account(&kind, &id, true);
            }),
        );
    }
    let instance = account.instance_id.clone();
    let open = ui.accounts.open.as_deref() == Some(account.instance_id.as_str());
    actions = actions.child(
        button(
            row().size(24., 24.).center(),
            &format!("{key}-toggle"),
            &format!("Settings of {}", account.label),
            t,
        )
        .fill(if open {
            t.overlay_selected
        } else {
            rune::Color::TRANSPARENT
        })
        .on_press(move |s: &mut State| {
            s.settings.accounts.open = Some(instance.clone());
        })
        .child(
            icon(if open { &icons::DOWN } else { &icons::RIGHT }, 12.).color(if open {
                t.ink_1
            } else {
                t.ink_3
            }),
        ),
    );
    let mut block = col().key(&key).w_full();
    if ui.hit.as_deref() == Some(account.label.as_str()) {
        block = block.fill(t.accent_soft);
    }
    block = block.child(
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
    );
    if open {
        // Everything the disclosure holds sits in a padded inset under the
        // row: the full usage breakdown, the sign-in flow, the actions.
        // The row already shows every usage window.
        let _ = width;
        let mut inset = col().gap(10.).px(16.).py(12.);
        inset = inset.child(login_flow(s, theme, account));
        inset = inset.child(account_actions(s, theme, account));
        block = block.child(el().w_full().fill(t.surface_sunk).py(1.).child(inset));
    }
    block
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

/// The sign-in flows one account offers, expanded under its block.
fn login_flow(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let t = theme.palette();
    let ui = &s.settings;
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    let (kind, id, instance) = (
        account.kind.clone(),
        account.id.clone(),
        account.instance_id.clone(),
    );
    let (kind_flow, id_flow, instance_flow) = (kind.clone(), id.clone(), instance.clone());
    let mut flow = row().items_center().gap(6.).flex_wrap();
    if ui.accounts.login.as_deref() == Some(instance.as_str()) {
        // The provider asked for a pasted code: the field is here.
        let code = ui
            .accounts
            .codes
            .get(&instance)
            .cloned()
            .unwrap_or_default();
        let instance_edit = instance.clone();
        let instance_submit = instance.clone();
        flow = flow.child(
            text_input(&code, type_::CODE_UI)
                .key(format!("{key}-code"))
                .w(280.)
                .h(28.)
                .single_line()
                .label(message("settings.providers.pasteCodePlaceholder"))
                .placeholder(message("settings.providers.pasteCodePlaceholder"), t.ink_3)
                .caret(t.ink_1, t.accent_soft)
                .fill(t.surface_sunk)
                .radius(radius::SM)
                .border_sides([1., 1., 1., 1.], t.line_2)
                .on_edit(move |s: &mut State| {
                    s.settings
                        .accounts
                        .codes
                        .entry(instance_edit.clone())
                        .or_default()
                })
                .on_submit(move |s: &mut State, _: &mut rune::Tx| {
                    let Some(code) = s
                        .settings
                        .accounts
                        .codes
                        .get(&instance_submit)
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
                    if s.settings.accounts.login.as_deref() == Some(instance.as_str()) {
                        s.settings.accounts.login = None;
                    }
                    s.settings.collect(s.source.server_mut());
                }),
        );
        flow = flow.child(quiet_action(
            &format!("{key}-cancel-login"),
            message("settings.providers.cancelLogin"),
            t,
            t.ink_2,
            move |s: &mut State| {
                if let Some(pending) = s.source.server_mut().pending_account_login() {
                    s.source
                        .server_mut()
                        .cancel_account_login(&pending.session_id);
                }
                if s.settings.accounts.login.as_deref() == Some(instance_flow.as_str()) {
                    s.settings.accounts.login = None;
                }
            },
        ));
        return flow;
    }
    let id_signin = id_flow.clone();
    let sign_in = match kind_flow.as_str() {
        "chatgpt" => ("settings.providers.signInChatGpt", true),
        "claude" | "antigravity" => ("settings.providers.signIn", false),
        _ => return flow,
    };
    let _ = (id, s);
    flow = flow.child(quiet_action(
        &format!("{key}-signin"),
        message(sign_in.0),
        t,
        t.ink_2,
        move |s: &mut State| {
            if sign_in.1 {
                s.source.server_mut().start_chatgpt_login(&id_signin, None);
            } else {
                s.source
                    .server_mut()
                    .start_provider_account_login(&kind_flow, &id_signin);
            }
            if let Some(pending) = s.source.server_mut().pending_account_login() {
                s.settings.accounts.login = Some(pending.session_id);
            }
            s.settings.collect(s.source.server_mut());
        },
    ));
    if kind == "chatgpt" && account.signed_in.unwrap_or(false) {
        let id_out = id_flow.clone();
        flow = flow.child(quiet_action(
            &format!("{key}-signout"),
            message("settings.providers.signOut"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source.server_mut().logout_chatgpt(&id_out);
                s.settings.collect(s.source.server_mut());
            },
        ));
        if !account.codex_verified {
            let id_pair = id_flow.clone();
            flow = flow.child(quiet_action(
                &format!("{key}-pair"),
                message("settings.providers.pairCodex"),
                t,
                t.ink_2,
                move |s: &mut State| {
                    s.source.server_mut().pair_chatgpt_codex(&id_pair, false);
                    s.settings.collect(s.source.server_mut());
                },
            ));
        } else {
            flow = flow.child(
                text(message("settings.providers.codexVerified"))
                    .font(type_::SMALL)
                    .color(t.ink_3),
            );
        }
    }
    flow
}

/// The row of quiet actions under one account.
fn account_actions(s: &State, theme: Theme, account: &ProviderAccountSummary) -> El {
    let t = theme.palette();
    let (kind, id) = (account.kind.clone(), account.id.clone());
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    let mut row_el = row().items_center().gap(6.).flex_wrap();
    if account.enabled {
        let (kind_off, id_off) = (kind.clone(), id.clone());
        row_el = row_el.child(quiet_action(
            &format!("{key}-disable"),
            message("settings.providers.disabled"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source
                    .server_mut()
                    .toggle_provider_account(&kind_off, &id_off, false);
            },
        ));
    } else {
        let (kind_on, id_on) = (kind.clone(), id.clone());
        row_el = row_el.child(quiet_action(
            &format!("{key}-enable"),
            message("settings.providers.statusOn"),
            t,
            t.ink_2,
            move |s: &mut State| {
                s.source
                    .server_mut()
                    .toggle_provider_account(&kind_on, &id_on, true);
            },
        ));
    }
    row_el = row_el.child(quiet_action(
        &format!("{key}-remove"),
        message("settings.providers.remove"),
        t,
        t.state_fail,
        move |s: &mut State| {
            s.source.server_mut().remove_provider_account(&kind, &id);
            s.settings.collect(s.source.server_mut());
        },
    ));
    let _ = s;
    row_el
}

fn quiet_action<S: 'static>(
    key: &str,
    label: &str,
    t: moxen_ui::Palette,
    ink: rune::Color,
    on_press: impl Fn(&mut S) + 'static,
) -> El {
    button(
        row().h(24.).px(8.).items_center().radius(radius::SM),
        key,
        label,
        t,
    )
    .on_press(on_press)
    .child(text(label).font(type_::SMALL).color(ink))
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

fn plan_tag(plan: &str, t: moxen_ui::Palette) -> El {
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
    for group in plan_usage_groups(&provider.windows) {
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
