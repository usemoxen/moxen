//! Usage-limit banner and continuation dialogs for Desktop, matching the TUI's
//! `useUsageLimitBanner`, `ContinueModal`, and `CancelAutoContinueModal`.
//!
//! Renders directly above the composer whenever the open thread is stopped at
//! a provider usage limit or has a scheduled `usage-reset` continuation waiting:
//! - Shows local reset/continuation clock time and live countdown (`in 1h 5m`).
//! - Offers **Continue at reset** (`ThreadAction::ContinueAtReset`),
//!   **In a new thread…** (`ContinueModal` -> `ThreadAction::Continue`, either
//!   starting immediately on another provider or scheduling at reset on the
//!   same provider), **Cancel continue** (`ThreadAction::CancelContinue`,
//!   asking whether to notify the parent on delegated tasks), and **Dismiss**.

use moxen_agent_data::{
    catalog::{Catalog, Selection, is_effort, knob_value},
    language,
    model::{ThreadAction, ThreadId, UsageLimitNotice},
};
use moxen_ui::{
    Theme, controls, icons,
    tokens::{Elevation, radius, type_},
};
use rune::{Color, El, Key, KeyEvent, col, el, icon, row, text};

use crate::state::State;

/// Open "Continue in a new thread" modal state (provider, model, effort picker).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContinueModal {
    pub thread_id: ThreadId,
    pub initial_instance: String,
    pub resets_at_ms: Option<i64>,
    pub selection: Selection,
}

impl ContinueModal {
    pub fn open(s: &State, thread_id: ThreadId, resets_at_ms: Option<i64>) -> Self {
        let current = s
            .source
            .server()
            .selection(thread_id)
            .unwrap_or_else(|| s.pickers.selection.clone());
        Self {
            thread_id,
            initial_instance: current.instance.clone(),
            resets_at_ms,
            selection: current,
        }
    }

    /// True when the chosen provider is still the thread's own limited
    /// provider and the reset hasn't passed yet (so the server schedules the
    /// new thread's first turn at reset + 1 min; switching provider starts now).
    pub fn waits_for_reset(&self, now_ms: i64) -> bool {
        self.resets_at_ms.is_some_and(|at| at > now_ms)
            && self.selection.instance == self.initial_instance
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Formats `target_ms` as local `HH:MM` (matching `transcript::clock`).
fn local_clock(target_ms: i64) -> String {
    moxen_agent_data::transcript::clock(target_ms)
}

/// Human countdown matching the TUI's `untilLabel`: `"in 1h 12m"` / `"in 4m"` / `"now"`.
pub fn until_label(target_ms: i64, now: i64) -> String {
    let diff = target_ms - now;
    if diff <= 0 {
        return language::desktop("now", "ahora").to_string();
    }
    let minutes = (diff + 59_999) / 60_000;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        if language::spanish() {
            format!("en {days}d {}h", hours % 24)
        } else {
            format!("in {days}d {}h", hours % 24)
        }
    } else if hours > 0 {
        if language::spanish() {
            format!("en {hours}h {}m", minutes % 60)
        } else {
            format!("in {hours}h {}m", minutes % 60)
        }
    } else if language::spanish() {
        format!("en {minutes}m")
    } else {
        format!("in {minutes}m")
    }
}

/// Usage-limit / auto-continuation banner drawn directly above the composer.
pub fn banner(
    s: &State,
    theme: Theme,
    thread_id: ThreadId,
    notice: &UsageLimitNotice,
) -> Option<El> {
    if notice.continue_at_ms.is_none()
        && s.dismissed_usage_limit
            .get(&thread_id)
            .is_some_and(|k| k == &notice.key)
    {
        return None;
    }

    let t = theme.palette();
    let now = now_ms();
    let accent = t.state_wait;
    let accent_ink = t.state_wait_ink;

    let mut title_row = row()
        .w_full()
        .items_center()
        .gap(8.)
        .child(el().size(7., 7.).radius(radius::FULL).fill(accent))
        .child(
            text(language::desktop("Usage limit", "Límite de uso"))
                .font(type_::UI_MEDIUM)
                .color(t.ink_1)
                .nowrap(),
        );
    if notice.wrap_up {
        title_row = title_row.child(
            row()
                .h(18.)
                .px(6.)
                .center()
                .radius(radius::FULL)
                .fill(accent.alpha(0.16))
                .child(
                    text(language::desktop("Wrapping up", "Cerrando"))
                        .font(type_::MICRO)
                        .color(accent_ink)
                        .nowrap(),
                ),
        );
    }
    if let Some(window) = &notice.window_label
        && !window.is_empty()
    {
        title_row = title_row.child(
            row()
                .h(18.)
                .px(6.)
                .center()
                .radius(radius::FULL)
                .fill(t.overlay_hover)
                .child(text(window).font(type_::MICRO).color(t.ink_2).nowrap()),
        );
    }
    title_row = title_row.child(el().grow(1.));

    // Right-side action controls.
    if notice.continue_at_ms.is_some() {
        if notice.has_assistant_reply {
            let resets_at = notice.resets_at_ms;
            let new_thread_label = language::desktop("In a new thread…", "En un hilo nuevo…");
            title_row = title_row.child(
                controls::button(
                    row().h(24.).px(9.).center().radius(radius::SM),
                    "usage-limit-new-thread",
                    new_thread_label,
                    t,
                )
                .radius(radius::SM)
                .fill(t.overlay_hover)
                .border(1., t.line_1)
                .on_press(move |s: &mut State| {
                    s.continue_modal = Some(ContinueModal::open(s, thread_id, resets_at));
                })
                .child(
                    text(new_thread_label)
                        .font(type_::MICRO)
                        .color(t.ink_1)
                        .nowrap(),
                ),
            );
        }
        let cancel_label = language::desktop("Cancel continue", "Cancelar continuación");
        let notifies_parent = notice.notifies_parent;
        title_row = title_row.child(
            controls::button(
                row().h(24.).px(9.).center().radius(radius::SM),
                "usage-limit-cancel-continue",
                cancel_label,
                t,
            )
            .radius(radius::SM)
            .fill(t.overlay_hover)
            .border(1., t.line_2)
            .on_press(move |s: &mut State| {
                if notifies_parent {
                    s.cancel_continue_confirm = Some(thread_id);
                } else {
                    s.source.server_mut().thread_action(
                        thread_id,
                        ThreadAction::CancelContinue {
                            notify_parent: true,
                        },
                    );
                }
            })
            .child(
                text(cancel_label)
                    .font(type_::MICRO)
                    .color(t.ink_2)
                    .nowrap(),
            ),
        );
    } else {
        if notice.resets_at_ms.is_some() {
            let continue_label = language::desktop("Continue at reset", "Continuar al renovarse");
            title_row = title_row.child(
                controls::button(
                    row().h(24.).px(10.).center().radius(radius::SM),
                    "usage-limit-continue-at-reset",
                    continue_label,
                    t,
                )
                .radius(radius::SM)
                .fill(t.accent)
                .hover_fill(t.accent.alpha(0.88))
                .on_press(move |s: &mut State| {
                    s.source
                        .server_mut()
                        .thread_action(thread_id, ThreadAction::ContinueAtReset);
                })
                .child(
                    text(continue_label)
                        .font(type_::MICRO)
                        .color(if matches!(theme, Theme::Dark) {
                            t.ink_inverse
                        } else {
                            Color::WHITE
                        })
                        .nowrap(),
                ),
            );
        }
        if notice.has_assistant_reply {
            let resets_at = notice.resets_at_ms;
            let new_thread_label = language::desktop("In a new thread…", "En un hilo nuevo…");
            title_row = title_row.child(
                controls::button(
                    row().h(24.).px(9.).center().radius(radius::SM),
                    "usage-limit-new-thread",
                    new_thread_label,
                    t,
                )
                .radius(radius::SM)
                .fill(t.overlay_hover)
                .border(1., t.line_2)
                .on_press(move |s: &mut State| {
                    s.continue_modal = Some(ContinueModal::open(s, thread_id, resets_at));
                })
                .child(
                    text(new_thread_label)
                        .font(type_::MICRO)
                        .color(t.ink_1)
                        .nowrap(),
                ),
            );
        }
        let dismiss_key = notice.key.clone();
        let dismiss_label = language::desktop("Dismiss", "Cerrar");
        title_row = title_row.child(
            controls::button(
                row().size(24., 24.).center().radius(radius::SM),
                "usage-limit-dismiss",
                dismiss_label,
                t,
            )
            .radius(radius::SM)
            .help(dismiss_label)
            .on_press(move |s: &mut State| {
                s.dismissed_usage_limit
                    .insert(thread_id, dismiss_key.clone());
            })
            .child(icon(&icons::CLOSE, 12.).color(t.ink_3)),
        );
    }

    // Detail line with local clock + countdown.
    let detail = if let Some(continue_at) = notice.continue_at_ms {
        let clock = local_clock(continue_at);
        let until = until_label(continue_at, now);
        row()
            .w_full()
            .items_center()
            .gap(4.)
            .child(
                text(language::desktop("Continues at", "Continúa a las"))
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .nowrap(),
            )
            .child(
                text(clock)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(accent_ink)
                    .nowrap(),
            )
            .child(
                text(format!("({until})"))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3)
                    .nowrap(),
            )
            .child(
                text(language::desktop(
                    "once the limit lifts · Tab queues follow-ups",
                    "cuando se renueve · Tab encola mensajes",
                ))
                .font(type_::SMALL)
                .color(t.ink_3)
                .truncate(),
            )
    } else if let Some(resets_at) = notice.resets_at_ms {
        let clock = local_clock(resets_at);
        let until = until_label(resets_at, now);
        row()
            .w_full()
            .items_center()
            .gap(4.)
            .child(
                text(language::desktop("Resets at", "Se renueva a las"))
                    .font(type_::SMALL)
                    .color(t.ink_2)
                    .nowrap(),
            )
            .child(
                text(clock)
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(accent_ink)
                    .nowrap(),
            )
            .child(
                text(format!("({until})"))
                    .font(type_::SMALL.features("'tnum' 1"))
                    .color(t.ink_3)
                    .nowrap(),
            )
    } else {
        row().w_full().child(
            text(language::desktop(
                "Resets when the provider's allowance rolls over.",
                "Se renueva cuando cambie la ventana del proveedor.",
            ))
            .font(type_::SMALL)
            .color(t.ink_2)
            .wrap(),
        )
    };

    Some(
        col()
            .key("usage-limit-banner")
            .w_full()
            .px(12.)
            .py(10.)
            .gap(5.)
            .radius(radius::LG)
            .fill(accent.alpha(0.08))
            .border(1., accent.alpha(0.28))
            .border_sides([0., 0., 0., 3.], accent)
            .child(title_row)
            .child(detail),
    )
}

/// Handles `Escape` / `Enter` when either usage-limit dialog is open.
pub fn key(s: &mut State, ev: &KeyEvent) -> bool {
    if s.cancel_continue_confirm.is_some() {
        if ev.key == Key::Escape {
            s.cancel_continue_confirm = None;
            return true;
        }
        return false;
    }
    if let Some(modal) = s.continue_modal.clone() {
        if ev.key == Key::Escape {
            s.continue_modal = None;
            return true;
        }
        if ev.key == Key::Enter && !ev.mods.shift && !ev.mods.cmd && !ev.mods.ctrl {
            confirm_continue(s, modal);
            return true;
        }
    }
    false
}

fn confirm_continue(s: &mut State, modal: ContinueModal) {
    s.continue_modal = None;
    s.awaiting_thread = true;
    s.source.server_mut().thread_action(
        modal.thread_id,
        ThreadAction::Continue {
            selection: Some(modal.selection),
        },
    );
}

fn offered_providers<'a>(
    catalog: &'a Catalog,
    current_instance: &str,
) -> Vec<&'a moxen_agent_data::catalog::Provider> {
    let mut list: Vec<_> = catalog.offerable().collect();
    if !list.iter().any(|p| p.instance == current_instance)
        && let Some(cur) = catalog.provider(current_instance)
    {
        list.push(cur);
    }
    list
}

/// Centered "Continue in a new thread" modal (provider, model, effort).
pub fn continue_modal_view(s: &State, theme: Theme) -> Option<El> {
    let modal = s.continue_modal.as_ref()?;
    let t = theme.palette();
    let catalog = s.pickers.catalog();
    let providers = offered_providers(catalog, &modal.selection.instance);
    let active_provider = catalog.provider(&modal.selection.instance);
    let models: Vec<_> = active_provider
        .map(|p| p.offerable_models(Some(&modal.selection.model)).collect())
        .unwrap_or_default();
    let active_model = catalog.model(&modal.selection);
    let effort_knobs: Vec<_> = active_model
        .map(|m| m.knobs.iter().filter(|k| is_effort(&k.id)).collect())
        .unwrap_or_default();

    let now = now_ms();
    let waits = modal.waits_for_reset(now);

    let mut body = col().w_full().gap(14.);

    // Status callout explaining immediate vs scheduled start.
    let (banner_tone, banner_text) = if waits {
        let at = modal.resets_at_ms.unwrap() + 60_000;
        let clock = local_clock(at);
        let until = until_label(at, now);
        (
            t.state_wait,
            if language::spanish() {
                format!(
                    "Empieza a las {clock} ({until}) al renovarse el límite. Cambia de proveedor para continuar ya."
                )
            } else {
                format!(
                    "Starts at {clock} ({until}) once the limit resets — switch provider to continue immediately."
                )
            },
        )
    } else {
        let provider_name = active_provider
            .map(|p| p.name.as_str())
            .unwrap_or(modal.selection.instance.as_str());
        (
            t.diff_add,
            if language::spanish() {
                format!("Empieza enseguida en {provider_name} con un relevo de este hilo.")
            } else {
                format!("Starts immediately on {provider_name} with a handoff of this thread.")
            },
        )
    };
    body = body.child(
        col()
            .w_full()
            .px(10.)
            .py(8.)
            .radius(radius::MD)
            .fill(banner_tone.alpha(0.10))
            .border(1., banner_tone.alpha(0.28))
            .child(
                text(banner_text)
                    .font(type_::SMALL)
                    .color(t.ink_1)
                    .w_full()
                    .wrap(),
            ),
    );

    // Provider selector strip.
    let mut prov_row = row().w_full().flex_wrap().gap(6.);
    for p in &providers {
        let selected = p.instance == modal.selection.instance;
        let instance = p.instance.clone();
        prov_row = prov_row.child(
            controls::button(
                row().h(28.).px(10.).center().radius(radius::MD),
                &format!("continue-provider-{}", p.instance),
                &p.name,
                t,
            )
            .radius(radius::MD)
            .fill(if selected {
                t.accent.alpha(0.16)
            } else {
                t.overlay_hover
            })
            .border(
                1.,
                if selected {
                    t.accent.alpha(0.45)
                } else {
                    t.line_1
                },
            )
            .on_press(move |s: &mut State| {
                if let Some(m) = s.continue_modal.as_mut()
                    && let Some(target_prov) = s.pickers.catalog().provider(&instance)
                {
                    let keep = (target_prov.instance == m.selection.instance)
                        .then_some(m.selection.model.as_str());
                    let offered: Vec<_> = target_prov.offerable_models(keep).collect();
                    let slug = offered
                        .iter()
                        .find(|model| Some(model.slug.as_str()) == keep)
                        .or_else(|| offered.iter().find(|model| model.default))
                        .or_else(|| offered.first())
                        .map(|model| model.slug.clone());
                    if let Some(slug) = slug {
                        m.selection =
                            s.pickers
                                .catalog()
                                .rebase(Some(&m.selection), &instance, &slug);
                    }
                }
            })
            .child(
                text(&p.name)
                    .font(type_::SMALL)
                    .color(if selected { t.accent_ink } else { t.ink_2 })
                    .nowrap(),
            ),
        );
    }
    body = body.child(
        col()
            .w_full()
            .gap(6.)
            .child(
                text(language::desktop("Provider", "Proveedor"))
                    .font(type_::MICRO)
                    .color(t.ink_3),
            )
            .child(prov_row),
    );

    // Model selector list.
    let mut model_col = col()
        .w_full()
        .gap(4.)
        .max_h(190.)
        .scroll(rune::ScrollSpec::default());
    for m_info in &models {
        let selected = m_info.slug == modal.selection.model;
        let slug = m_info.slug.clone();
        let instance = modal.selection.instance.clone();
        model_col = model_col.child(
            controls::button(
                row().w_full().h(32.).px(10.).items_center().gap(8.),
                &format!("continue-model-{}", m_info.slug),
                &m_info.name,
                t,
            )
            .radius(radius::MD)
            .fill(if selected {
                t.overlay_selected
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut State| {
                if let Some(m) = s.continue_modal.as_mut() {
                    m.selection = s
                        .pickers
                        .catalog()
                        .rebase(Some(&m.selection), &instance, &slug);
                }
            })
            .child(
                text(&m_info.name)
                    .font(type_::UI)
                    .color(if selected { t.ink_1 } else { t.ink_2 })
                    .grow(1.)
                    .truncate(),
            )
            .children(
                m_info
                    .effort_range()
                    .map(|r| text(r).font(type_::MICRO).color(t.ink_3).nowrap()),
            )
            .child(if selected {
                icon(&icons::CHECK, 13.).color(t.accent_ink)
            } else {
                el().w(13.)
            }),
        );
    }
    body = body.child(
        col()
            .w_full()
            .gap(6.)
            .child(
                text(language::desktop("Model", "Modelo"))
                    .font(type_::MICRO)
                    .color(t.ink_3),
            )
            .child(
                col()
                    .w_full()
                    .padding(4.)
                    .radius(radius::MD)
                    .fill(t.surface_sunk)
                    .border(1., t.line_1)
                    .child(model_col),
            ),
    );

    // Reasoning effort segmented rows (when the model has effort choices).
    for knob in effort_knobs {
        let current_val = knob_value(knob, &modal.selection);
        let mut segs = row()
            .w_full()
            .gap(4.)
            .padding(3.)
            .radius(radius::MD)
            .fill(t.surface_sunk)
            .border(1., t.line_1);
        for choice in &knob.choices {
            let on = current_val.as_deref() == Some(choice.id.as_str());
            let knob_id = knob.id.clone();
            let choice_id = choice.id.clone();
            let mut btn = controls::button(
                row().grow(1.).h(26.).px(8.).center().radius(radius::SM),
                &format!("continue-effort-{}-{}", knob.id, choice.id),
                &choice.label,
                t,
            )
            .radius(radius::SM)
            .on_press(move |s: &mut State| {
                if let Some(m) = s.continue_modal.as_mut() {
                    m.selection = m.selection.with_option(&knob_id, &choice_id);
                }
            })
            .child(
                text(&choice.label)
                    .font(type_::SMALL)
                    .color(if on { t.ink_1 } else { t.ink_3 })
                    .nowrap(),
            );
            if on {
                btn = btn.fill(t.surface_raised).border(1., t.line_1);
            }
            segs = segs.child(btn);
        }
        body = body.child(
            col()
                .w_full()
                .gap(6.)
                .child(text(&knob.label).font(type_::MICRO).color(t.ink_3))
                .child(segs),
        );
    }

    let confirm_label = if waits {
        language::desktop("Schedule continuation", "Programar continuación")
    } else {
        language::desktop("Continue in new thread", "Continuar en hilo nuevo")
    };
    let cancel_label = language::desktop("Cancel", "Cancelar");
    let modal_clone = modal.clone();

    let footer =
        row()
            .w_full()
            .items_center()
            .justify_end()
            .gap(8.)
            .pt(4.)
            .child(
                controls::button(
                    row().h(30.).px(12.).center().radius(radius::MD),
                    "continue-modal-cancel",
                    cancel_label,
                    t,
                )
                .radius(radius::MD)
                .fill(t.overlay_hover)
                .on_press(|s: &mut State| s.continue_modal = None)
                .child(text(cancel_label).font(type_::SMALL).color(t.ink_2)),
            )
            .child(
                controls::button(
                    row().h(30.).px(14.).center().radius(radius::MD),
                    "continue-modal-confirm",
                    confirm_label,
                    t,
                )
                .radius(radius::MD)
                .fill(t.accent)
                .hover_fill(t.accent.alpha(0.88))
                .on_press(move |s: &mut State| confirm_continue(s, modal_clone.clone()))
                .child(text(confirm_label).font(type_::SMALL).color(
                    if matches!(theme, Theme::Dark) {
                        t.ink_inverse
                    } else {
                        Color::WHITE
                    },
                )),
            );

    let card = Elevation::Modal.apply(
        col()
            .key("continue-modal")
            .w(480.)
            .padding(18.)
            .gap(14.)
            .radius(radius::XL)
            .fill(t.surface_float)
            .on_press(|_: &mut State| {})
            .child(
                row()
                    .w_full()
                    .items_center()
                    .child(
                        text(language::desktop(
                            "Continue in a new thread",
                            "Continuar en un hilo nuevo",
                        ))
                        .font(type_::TITLE)
                        .color(t.ink_1)
                        .grow(1.),
                    )
                    .child(
                        controls::button(
                            row().size(26., 26.).center().radius(radius::SM),
                            "continue-modal-close",
                            cancel_label,
                            t,
                        )
                        .on_press(|s: &mut State| s.continue_modal = None)
                        .child(icon(&icons::CLOSE, 14.).color(t.ink_3)),
                    ),
            )
            .child(body)
            .child(footer),
        theme,
    );

    Some(
        row()
            .key("continue-modal-scrim")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(0.54))
            .on_press(|s: &mut State| s.continue_modal = None)
            .child(card),
    )
}

/// Confirmation dialog when cancelling a delegated task's automatic continuation
/// (`CancelAutoContinueModal` parity).
pub fn cancel_confirm_view(s: &State, theme: Theme) -> Option<El> {
    let thread_id = s.cancel_continue_confirm?;
    let t = theme.palette();
    let keep_label = language::desktop("Keep waiting", "Seguir esperando");
    let silent_label = language::desktop("Cancel silently", "Cancelar sin avisar");
    let notify_label = language::desktop("Cancel & notify parent", "Cancelar y avisar al padre");

    let card = Elevation::Modal.apply(
        col()
            .key("cancel-continue-modal")
            .w(420.)
            .padding(18.)
            .gap(12.)
            .radius(radius::XL)
            .fill(t.surface_float)
            .on_press(|_: &mut State| {})
            .child(
                text(language::desktop(
                    "Cancel scheduled continuation?",
                    "¿Cancelar la continuación programada?",
                ))
                .font(type_::TITLE)
                .color(t.ink_1),
            )
            .child(
                text(language::desktop(
                    "This delegated task reports to a parent thread. Choose whether to notify the parent that the automatic continue was cancelled.",
                    "Esta tarea delegada avisa a su hilo padre. Elige si avisar al padre de que se canceló la continuación automática.",
                ))
                .font(type_::SMALL)
                .color(t.ink_2)
                .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.)
                    .pt(4.)
                    .child(
                        controls::button(
                            row().h(28.).px(10.).center().radius(radius::MD),
                            "cancel-continue-keep",
                            keep_label,
                            t,
                        )
                        .fill(t.overlay_hover)
                        .on_press(|s: &mut State| s.cancel_continue_confirm = None)
                        .child(text(keep_label).font(type_::SMALL).color(t.ink_2)),
                    )
                    .child(
                        controls::button(
                            row().h(28.).px(10.).center().radius(radius::MD),
                            "cancel-continue-silent",
                            silent_label,
                            t,
                        )
                        .fill(t.overlay_hover)
                        .border(1., t.line_2)
                        .on_press(move |s: &mut State| {
                            s.cancel_continue_confirm = None;
                            s.source.server_mut().thread_action(
                                thread_id,
                                ThreadAction::CancelContinue {
                                    notify_parent: false,
                                },
                            );
                        })
                        .child(text(silent_label).font(type_::SMALL).color(t.ink_1)),
                    )
                    .child(
                        controls::button(
                            row().h(28.).px(10.).center().radius(radius::MD),
                            "cancel-continue-notify",
                            notify_label,
                            t,
                        )
                        .fill(t.state_fail)
                        .on_press(move |s: &mut State| {
                            s.cancel_continue_confirm = None;
                            s.source.server_mut().thread_action(
                                thread_id,
                                ThreadAction::CancelContinue {
                                    notify_parent: true,
                                },
                            );
                        })
                        .child(text(notify_label).font(type_::SMALL).color(Color::WHITE)),
                    ),
            ),
        theme,
    );

    Some(
        row()
            .key("cancel-continue-scrim")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(0.54))
            .on_press(|s: &mut State| s.cancel_continue_confirm = None)
            .child(card),
    )
}
