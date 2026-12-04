//! The servers screen: this machine and its own server, remote access
//! and its toggle, the pairing code that admits a device, the devices
//! already paired, and the flow that pairs this machine to another
//! server — all from the settings module's remote answers.

use moxen_agent_data::{
    language::{self, message},
    model::ThreadSource,
    settings::RemoteState,
};
use moxen_ui::{Theme, controls::button, field, tokens::type_};
use rune::{Color, El, ScrollSpec, col, el, row, text};

use crate::State;

/// The whole overlay: a scrim, and the modal over it.
pub fn view(s: &State, theme: Theme, width: f32, height: f32) -> El {
    let t = theme.palette();
    let modal_w = 640f32.min(width - 48.);
    let modal_h = (height * 0.85).clamp(320., 640.);
    let modal_x = ((width - modal_w) / 2.).max(0.);
    let modal_y = ((height - modal_h) / 2.).max(0.);
    let remote = s
        .experience
        .servers
        .remote()
        .and_then(|answer| match &*answer {
            Ok(value) => Some(value.clone()),
            Err(_) => None,
        });
    let mut body = col().key("servers-body").w_full().gap(16.);
    body = body.child(machine_card(remote.as_ref(), theme));
    body = body.child(pairing_card(remote.as_ref(), theme));
    body = body.child(devices_card(remote.as_ref(), theme));
    body = body.child(pair_with_server(s, theme));
    if let Some(notice) = &s.experience.notice {
        body = body.child(field::inline_notice("servers-notice", notice, false, t));
    }
    let modal = moxen_ui::tokens::Elevation::Modal.apply(
        col()
            .key("servers-modal")
            .role("dialog")
            .label(message("remote.switch_server_d047"))
            .absolute(modal_x, modal_y)
            .w(modal_w)
            .h(modal_h)
            .radius(16.)
            .fill(t.surface_canvas)
            .clip_rounded(16.)
            .modal(true, |s: &mut State| s.experience.servers_open = false)
            .child(
                row()
                    .key("servers-head")
                    .w_full()
                    .h(52.)
                    .items_center()
                    .px(20.)
                    .border_sides([0., 0., 1., 0.], t.line_1)
                    .child(
                        text(message("remote.switch_server_d047"))
                            .font(type_::TITLE)
                            .color(t.ink_1)
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(
                        button(
                            row().size(28., 28.).center(),
                            "servers-close",
                            language::desktop("Close", "Cerrar"),
                            t,
                        )
                        .fill(Color::TRANSPARENT)
                        .on_press(|s: &mut State| s.experience.servers_open = false)
                        .child(rune::icon(&moxen_ui::icons::CLOSE, 14.).color(t.ink_2)),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .grow(1.)
                    .min_h(0.)
                    .scroll(ScrollSpec::default())
                    .scroll_edge_fade(8.)
                    .child(col().w_full().px(20.).py(16.).gap(16.).child(body)),
            ),
        theme,
    );
    let scrim = el()
        .key("servers-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(t.scrim)
        .on_press(|s: &mut State| s.experience.servers_open = false);
    el().key("servers-overlay")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .child(scrim)
        .child(modal)
}

/// The "this machine" card with the state of its remote access.
fn machine_card(state: Option<&RemoteState>, theme: Theme) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("servers-machine-card")
        .w_full()
        .gap(10.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(16.)
        .py(14.);
    let mut head = row().w_full().items_center().gap(10.);
    head = head.child(
        text(message("remote.this_machine_b584"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .grow(1.)
            .min_w(0.)
            .wrap(),
    );
    match state {
        Some(state) if state.enabled => {
            head = head.child(
                row()
                    .h(20.)
                    .px(6.)
                    .items_center()
                    .radius(4.)
                    .fill(t.diff_add_soft)
                    .child(
                        text(language::desktop("on", "activado"))
                            .font(type_::SMALL)
                            .color(t.diff_add),
                    ),
            );
        }
        _ => {
            head = head.child(
                row()
                    .h(20.)
                    .px(6.)
                    .items_center()
                    .radius(4.)
                    .fill(t.overlay_hover)
                    .child(
                        text(language::desktop("off", "desactivado"))
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    ),
            );
        }
    }
    card = card.child(head);
    card = card.child(
        text(message("remote.its_own_moxen_server_956f"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    );
    if let Some(state) = state
        && let Some(address) = state.listening.first()
    {
        card = card.child(
            text(address.trim())
                .font(type_::CODE_UI)
                .color(t.ink_2)
                .w_full()
                .wrap(),
        );
    }
    // The remote access toggle, in the catalog's own words.
    let enabled = state.is_some_and(|state| state.enabled);
    card = card.child(
        field::secondary_button(
            "servers-toggle-remote",
            if enabled {
                message("remote.turn_remote_access_off_bbaa")
            } else {
                message("remote.turn_remote_access_on_7134")
            },
            theme,
        )
        .on_press(|s: &mut State| {
            // The mock's remote answer carries the switch's state; the
            // source has no call to flip it, so the notice says what
            // the button would do.
            s.experience.notice = Some(
                language::desktop(
                    "Remote access changes live in settings.",
                    "Los cambios del acceso remoto viven en los ajustes.",
                )
                .to_string(),
            );
        }),
    );
    card
}

/// The pairing card: the code that admits a device, or the button that
/// shows one.
fn pairing_card(state: Option<&RemoteState>, theme: Theme) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("servers-pairing")
        .w_full()
        .gap(10.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(16.)
        .py(14.);
    card = card.child(
        text(message("remote.pair_a_device_with_6aa2"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    card = card.child(
        text(message("remote.on_the_other_machine_a09e"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    );
    match state.and_then(|state| state.pairing.clone()) {
        Some(pairing) => {
            card = card.child(
                text(pairing.code.trim())
                    .font(type_::DISPLAY)
                    .color(t.accent_ink)
                    .w_full()
                    .wrap(),
            );
            let mut addresses = col().w_full().gap(2.);
            for address in &pairing.addresses {
                addresses = addresses.child(
                    text(address.trim())
                        .font(type_::CODE_UI)
                        .color(t.ink_2)
                        .w_full()
                        .wrap(),
                );
            }
            card = card.child(addresses);
            card = card.child(
                field::secondary_button(
                    "servers-cancel-pairing",
                    language::desktop("Hide the code", "Ocultar el código"),
                    theme,
                )
                .on_press(|s: &mut State| {
                    s.experience.servers.cancel_pairing();
                }),
            );
        }
        None => {
            card = card.child(
                field::primary_button(
                    "servers-show-pairing",
                    message("remote.show_pairing_code_1dba"),
                    t,
                )
                .on_press(|s: &mut State| {
                    s.experience.servers.read_remote();
                    s.experience.servers.pair_remote();
                }),
            );
        }
    }
    card
}

/// The devices already paired, each with the button that forgets it.
fn devices_card(state: Option<&RemoteState>, theme: Theme) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("servers-devices")
        .w_full()
        .gap(8.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(16.)
        .py(14.);
    card = card.child(
        text(message("remote.paired_devices_3d65"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    let devices = state.map(|state| state.devices.clone()).unwrap_or_default();
    if devices.is_empty() {
        card = card.child(
            text(language::desktop("None yet.", "Aún ninguno."))
                .font(type_::SMALL)
                .color(t.ink_3)
                .w_full()
                .wrap(),
        );
    }
    for device in &devices {
        let mut row_el = row()
            .key(format!("servers-device-{}", device.id))
            .w_full()
            .items_center()
            .gap(8.);
        row_el = row_el.child(
            text(device.name.trim())
                .font(type_::UI)
                .color(t.ink_1)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        );
        row_el = row_el.child(
            text(if device.connections == 1 {
                language::desktop("1 connection", "1 conexión").to_string()
            } else {
                language::desktop("{n} connections", "{n} conexiones")
                    .replace("{n}", &device.connections.to_string())
            })
            .font(type_::SMALL)
            .color(t.ink_3),
        );
        let id = device.id.clone();
        let name = device.name.clone();
        row_el = row_el.child(
            field::danger_button(
                &format!("servers-revoke-{}", device.id),
                language::desktop("Forget", "Olvidar"),
                t,
            )
            .on_press(move |s: &mut State| {
                s.experience.servers.revoke_device(&id);
                s.experience.notice = Some(language::fill(
                    "remote.revoked",
                    &[("{name}", name.as_str())],
                ));
            }),
        );
        card = card.child(row_el);
    }
    card
}

/// The flow that pairs this machine to another server: the address and
/// the code it shows, drafted here until the source grows the call.
fn pair_with_server(s: &State, theme: Theme) -> El {
    let t = theme.palette();
    let mut card = col()
        .key("servers-pair-with")
        .w_full()
        .gap(10.)
        .radius(12.)
        .fill(t.surface_raised)
        .px(16.)
        .py(14.);
    card = card.child(
        text(message("remote.pair_with_a_server_e137"))
            .font(type_::UI_MEDIUM)
            .color(t.ink_1)
            .w_full()
            .wrap(),
    );
    card = card.child(
        text(message("remote.address_and_the_code_15c2"))
            .font(type_::SMALL)
            .color(t.ink_3)
            .w_full()
            .wrap(),
    );
    card = card.child(field::one_line_field(
        "servers-pair-address",
        message("remote.address_2bf1"),
        &s.experience.pair_address,
        240.,
        false,
        "192.168.1.2:47317",
        t,
    ));
    card = card.child(field::one_line_field(
        "servers-pair-code",
        language::desktop("Code", "Código"),
        &s.experience.pair_code,
        240.,
        false,
        "ABCD-EFGH",
        t,
    ));
    card = card.child(
        field::primary_button(
            "servers-pair-run",
            language::desktop("Pair", "Emparejar"),
            t,
        )
        .on_press(|s: &mut State| {
            // The source has no pair-with call yet; the draft stands and
            // the notice says so.
            s.experience.notice = Some(
                language::desktop(
                    "Pairing with another server is not wired to the mock \\
yet; the draft stands.",
                    "Emparejar con otro servidor aún no está conectado al \\
mock; el borrador queda preparado.",
                )
                .to_string(),
            );
        }),
    );
    card
}
