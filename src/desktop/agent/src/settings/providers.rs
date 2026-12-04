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
    let accounts = account_list(s.source.server());
    let mut rows: Vec<El> = Vec::new();
    for account in &accounts {
        rows.push(account_block(s, theme, account, width));
    }
    for (page, instance, mark) in SINGLE_PROVIDERS {
        if provider_enabled(snapshot, page) {
            rows.push(single_provider_block(s, theme, page, instance, mark));
        }
    }
    rows.push(add_link(s, theme, None));
    rows.extend(add_form(s, theme));
    let mut out = vec![field::group(
        "providers-accounts",
        Some(message("settings.providers.accountsHeading")),
        Some(language::desktop(
            "Each provider runs its official client with the account's own sign-in.",
            "Cada proveedor ejecuta su cliente oficial con la sesión propia de la cuenta.",
        )),
        rows,
        theme,
    )];
    out.push(updates_group(s, theme));
    out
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
    rows.push(add_link(s, theme, Some(kind.clone())));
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

fn add_link(s: &State, theme: Theme, kind: Option<String>) -> El {
    let t = theme.palette();
    let _ = s;
    let mut link = field::link_button(
        "providers-account-add",
        message("settings.providers.addTitle"),
        t,
    );
    link = link.on_press(move |s: &mut State| {
        let kind = kind.clone().unwrap_or_else(|| ACCOUNT_KINDS[0].to_string());
        s.settings.accounts.add = Some((kind, TextEdit::default(), TextEdit::default()));
    });
    row().px(16.).py(10.).child(link)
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
fn account_block(s: &State, theme: Theme, account: &ProviderAccountSummary, width: f32) -> El {
    let ui = &s.settings;
    let t = theme.palette();
    let key = format!("account-{}", account.instance_id.replace(['/', '.'], "-"));
    // The name column: the account's mark, its name, its plan chip.
    let mut name_col = col().gap(2.).child(
        text(if let Some(email) = &account.email {
            email.clone()
        } else {
            account.label.clone()
        })
        .font(type_::UI_MEDIUM)
        .color(t.ink_1),
    );
    if let Some(reason) = &account.disabled_reason {
        name_col = name_col.child(text(reason).font(type_::SMALL).color(t.state_fail_ink));
    } else if account.signed_in == Some(false) {
        name_col = name_col.child(
            text(message("settings.providers.notSignedIn"))
                .font(type_::SMALL)
                .color(t.ink_3),
        );
    } else if ui.accounts.login.as_deref() == Some(account.instance_id.as_str()) {
        name_col = name_col.child(
            text(message("settings.providers.signingIn"))
                .font(type_::SMALL)
                .color(t.state_wait_ink),
        );
    }
    let mut left = row()
        .items_center()
        .gap(10.)
        .child(provider_tile(&account.kind, t));
    if let Some(plan) = &account.plan_type {
        left = left.child(name_col).child(plan_tag(plan, t));
    } else {
        left = left.child(name_col);
    }
    // The centre: the plan's meter and how long until it resets.
    let centre = usage_meter(s.source.server(), theme, &account.instance_id);
    // The actions: in-use mark or switch, and the settings disclosure.
    let mut actions = row().items_center().gap(8.);
    if account.enabled && account.disabled_reason.is_none() {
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
    } else if account.disabled_reason.is_none() {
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
        .child(icon(&icons::SLIDERS, 13.).color(if open { t.ink_1 } else { t.ink_2 })),
    );
    let mut block = col().key(&key).w_full();
    if ui.hit.as_deref() == Some(account.label.as_str()) {
        block = block.fill(t.accent_soft);
    }
    block = block.child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .px(16.)
            .py(8.)
            .min_h(44.)
            .child(left)
            .child(centre)
            .child(actions),
    );
    if open {
        // Everything the disclosure holds sits in a padded inset under the
        // row: the full usage breakdown, the sign-in flow, the actions.
        let mut inset = col().gap(10.).px(16.).py(12.);
        inset = inset.child(usage_bars(
            s.source.server(),
            theme,
            &account.instance_id,
            width,
        ));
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
fn single_provider_block(s: &State, theme: Theme, page: &str, instance: &str, mark: &str) -> El {
    let t = theme.palette();
    let key = format!("provider-row-{}", mark);
    let left = row()
        .items_center()
        .gap(10.)
        .child(provider_tile(mark, t))
        .child(
            col()
                .gap(2.)
                .child(
                    text(super::nav_label(page))
                        .font(type_::UI_MEDIUM)
                        .color(t.ink_1),
                )
                .child(
                    text(language::desktop(
                        "One sign-in for the whole client, not an account.",
                        "Una sesión para todo el cliente, no una cuenta.",
                    ))
                    .font(type_::SMALL)
                    .color(t.ink_3),
                ),
        );
    let page_key = page.to_string();
    let open = button(
        row()
            .h(28.)
            .px(10.)
            .items_center()
            .gap(6.)
            .radius(radius::SM),
        &format!("{key}-open"),
        &format!("Settings of {}", super::nav_label(page)),
        t,
    )
    .on_press(move |s: &mut State| {
        s.settings
            .open_page(s.source.server_mut(), page_key.as_str())
    })
    .child(icon(&icons::SLIDERS, 13.).color(t.ink_2))
    .child(
        text(message("skills.edit"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1),
    );
    col().key(&key).w_full().child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .px(16.)
            .py(8.)
            .min_h(44.)
            .child(left)
            .child(usage_meter(s.source.server(), theme, instance))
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

fn provider_tile(kind: &str, t: moxen_ui::Palette) -> El {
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

/// The one-line meter an account row carries in its centre: the plan's
/// primary window, how full it is, and when it resets.
fn usage_meter(source: &dyn ThreadSource, theme: Theme, instance: &str) -> El {
    let t = theme.palette();
    let limits: Option<std::sync::Arc<moxen_agent_data::usage::LimitsData>> = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let Some(provider) = provider_limits(limits.as_deref(), catalog.as_deref(), instance) else {
        return row().grow(1.);
    };
    let groups = plan_usage_groups(&provider.windows);
    let Some(usage_row) = groups.first().and_then(|group| group.rows.first()) else {
        return row().grow(1.);
    };
    let percent = (usage_row.used_percent.clamp(0., 100.) / 100.).min(1.);
    let high = usage_row.used_percent > 55.;
    row()
        .grow(1.)
        .min_w(0.)
        .max_w(280.)
        .items_center()
        .gap(8.)
        .child(
            row()
                .grow(1.)
                .min_w(0.)
                .h(4.)
                .radius(radius::FULL)
                .fill(t.overlay_pressed)
                .child(
                    el().h(4.)
                        .w((160. * percent as f32).max(4.))
                        .radius(radius::FULL)
                        .fill(if high { t.state_wait } else { t.accent }),
                ),
        )
        .child(
            text(format!("{}%", usage_row.used_percent.round()))
                .font(type_::SMALL)
                .color(if high { t.state_wait_ink } else { t.ink_2 })
                .w(32.),
        )
        .children(usage_row.resets_at.as_deref().map(|reset| {
            row()
                .items_center()
                .gap(4.)
                .child(icon(&icons::REFRESH, 11.).color(t.ink_3))
                .child(text(remaining(reset)).font(type_::SMALL).color(t.ink_3))
        }))
}

fn usage_bars(source: &dyn ThreadSource, theme: Theme, instance: &str, width: f32) -> El {
    let t = theme.palette();
    let limits: Option<std::sync::Arc<moxen_agent_data::usage::LimitsData>> = source.limits();
    let catalog = match source.catalog() {
        moxen_agent_data::catalog::CatalogState::Ready(catalog) => Some(catalog),
        _ => None,
    };
    let Some(provider) = provider_limits(limits.as_deref(), catalog.as_deref(), instance) else {
        return col();
    };
    let groups = plan_usage_groups(&provider.windows);
    let track_width = (width - 320.).max(80.);
    let mut col_el = col().gap(6.);
    for group in &groups {
        for usage_row in &group.rows {
            let percent = (usage_row.used_percent.clamp(0., 100.) / 100.).min(1.);
            let high = usage_row.used_percent > 55.;
            let fill = el()
                .h(4.)
                .w((track_width * percent as f32).max(4.))
                .radius(radius::FULL)
                .fill(if high { t.state_wait } else { t.accent });
            col_el = col_el.child(
                row()
                    .items_center()
                    .gap(8.)
                    .child(
                        text(&usage_row.label)
                            .font(type_::SMALL)
                            .color(t.ink_2)
                            .w(64.),
                    )
                    .child(
                        row()
                            .grow(1.)
                            .min_w(0.)
                            .h(4.)
                            .radius(radius::FULL)
                            .fill(t.overlay_pressed)
                            .child(fill),
                    )
                    .child(
                        text(format!("{}%", usage_row.used_percent.round()))
                            .font(type_::SMALL)
                            .color(if high { t.state_wait_ink } else { t.ink_2 })
                            .w(36.),
                    )
                    .children(usage_row.resets_at.as_deref().map(|reset| {
                        row()
                            .items_center()
                            .gap(3.)
                            .child(icon(&icons::REFRESH, 11.).color(t.ink_3))
                            .child(text(remaining(reset)).font(type_::SMALL).color(t.ink_3))
                    })),
            );
        }
    }
    if let Some(reason) = &provider.unavailable {
        col_el = col_el.child(text(reason.clone()).font(type_::SMALL).color(t.ink_3));
    }
    col_el
}

/// How long until a reset time, as the prototype's reset column shows.
fn remaining(iso: &str) -> String {
    let (Ok(target), now) = (
        iso.trim().parse::<jiff::Timestamp>(),
        jiff::Timestamp::now(),
    ) else {
        return String::new();
    };
    let seconds = (target.as_millisecond() - now.as_millisecond()).max(0) / 1000;
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let minutes = (seconds % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

/// The updates group: each updatable provider's newest release, one update
/// button each, and update-all.
fn updates_group(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let updates = s
        .source
        .server()
        .updates()
        .and_then(|arc| match arc.as_ref() {
            Ok(state) => Some(state.clone()),
            Err(_) => None,
        });
    let mut rows: Vec<El> = Vec::new();
    if let Some(state) = &updates {
        for provider in &state.providers {
            let name = match provider.id.as_str() {
                "claude" => "Claude Code",
                "codex" => "Codex",
                "opencode" => "OpenCode",
                "antigravity" => "Antigravity",
                "vibe" => "Mistral Vibe",
                other => other,
            };
            let id = provider.id.clone();
            let latest = provider.latest.clone();
            rows.push(
                row()
                    .key(format!("update-{}", provider.id))
                    .w_full()
                    .items_center()
                    .gap(12.)
                    .px(16.)
                    .py(8.)
                    .min_h(44.)
                    .child(
                        col()
                            .gap(2.)
                            .child(text(name).font(type_::UI_MEDIUM).color(t.ink_1))
                            .child(
                                text(if let Some(latest) = latest.as_deref() {
                                    language::fill(
                                        "settings.update.available",
                                        &[("{latest}", latest), ("{channel}", "")],
                                    )
                                } else {
                                    message("settings.update.checkingLatest").to_string()
                                })
                                .font(type_::SMALL)
                                .color(t.ink_3),
                            ),
                    )
                    .child(el().grow(1.))
                    .child(
                        field::secondary_button(
                            &format!("update-{}-run", provider.id),
                            message("settings.providers.updateLabel"),
                            theme,
                        )
                        .on_press(move |s: &mut State| {
                            s.source.server_mut().update_provider(&id);
                            s.settings.collect(s.source.server_mut());
                        }),
                    ),
            );
        }
    }
    // The card's footer: the version line the TUI's providerVersionLine
    // words spell, with update-all beside it, as one row.
    let line = updates
        .as_ref()
        .map(UpdateState::line)
        .unwrap_or_else(|| message("settings.update.checking").to_string());
    rows.push(
        row()
            .key("updates-footer")
            .w_full()
            .items_center()
            .gap(12.)
            .px(16.)
            .py(10.)
            .border_sides([1., 0., 0., 0.], t.line_1)
            .fill(t.surface_sunk)
            .child(
                text(line)
                    .font(type_::SMALL)
                    .color(t.ink_3)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            )
            .children(
                updates
                    .as_ref()
                    .is_some_and(|state| !state.providers.is_empty())
                    .then(|| {
                        field::primary_button(
                            "update-all",
                            message("settings.providers.updateAllButton"),
                            t,
                        )
                        .on_press(|s: &mut State| {
                            s.source.server_mut().update_all_providers();
                            s.settings.collect(s.source.server_mut());
                        })
                    }),
            ),
    );
    field::group(
        "providers-updates",
        Some(language::desktop("Updates", "Actualizaciones")),
        None,
        rows,
        theme,
    )
}
