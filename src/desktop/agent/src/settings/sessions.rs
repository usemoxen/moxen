//! The Sessions and usage page, regrouped as the v3 redesign draws it:
//! Idle sessions, Usage limits (combining Session % and Weekly % into one
//! "Keep in reserve" row, with "Continues in a row" indented under its
//! toggle), and Recovery (segmented Same thread / New thread choices with
//! cold-cache thresholds indented under "After a long usage wait").

use moxen_agent_data::{
    language,
    settings::{SettingKind, SettingValue, SettingView, Snapshot},
};
use moxen_ui::{Theme, field, tokens::type_};
use rune::{El, col, row, text};

use crate::State;

use super::{Ui, labels, render};

const SESSION_TTL: &str = "sessionTtl";
const FORGOTTEN: &str = "backgroundForgottenAfter";
const USAGE_PROTECTION: &str = "usageProtection";
const MIN_SESSION: &str = "usageMinimumSession";
const MIN_WEEKLY: &str = "usageMinimumWeekly";
const AUTO_CONTINUE: &str = "autoContinueAtUsageLimit";
const CONTINUE_MAX: &str = "usageLimitContinues";
const RECOVERY: &str = "usageRecovery";
const CONTINUATION: &str = "usageContinuation";
const COLD_RESUME: &str = "usageColdResume";
const COLD_AFTER: &str = "usageColdResumeAfter";
const COLD_TOKENS: &str = "usageColdResumeTokens";

const KNOWN: [&str; 12] = [
    SESSION_TTL,
    FORGOTTEN,
    USAGE_PROTECTION,
    MIN_SESSION,
    MIN_WEEKLY,
    AUTO_CONTINUE,
    CONTINUE_MAX,
    RECOVERY,
    CONTINUATION,
    COLD_RESUME,
    COLD_AFTER,
    COLD_TOKENS,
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

    // 1. Idle sessions
    let mut idle = vec![];
    push_row(
        &mut idle,
        s,
        ui,
        snapshot,
        SESSION_TTL,
        Some(language::desktop(
            "Keep idle sessions warm for",
            "Mantener sesiones inactivas",
        )),
        Some(Some(language::desktop(
            "After that the session ends; the next message resumes it",
            "Pasado ese tiempo termina; el siguiente mensaje la retoma",
        ))),
        theme,
        width,
        popups,
    );
    push_row(
        &mut idle,
        s,
        ui,
        snapshot,
        FORGOTTEN,
        None,
        Some(Some(language::desktop(
            "Only flagged in task status; Moxen never stops it",
            "Solo se marca en el estado; Moxen nunca la detiene",
        ))),
        theme,
        width,
        popups,
    );
    if !idle.is_empty() {
        out.push(titled(
            language::desktop("Idle sessions", "Sesiones inactivas"),
            field::group("sessions-idle", None, None, idle, theme),
            theme,
        ));
    }

    // 2. Usage limits
    let mut limits = vec![];
    push_row(
        &mut limits,
        s,
        ui,
        snapshot,
        USAGE_PROTECTION,
        None,
        Some(Some(language::desktop(
            "What happens as a plan's allowance runs low",
            "Qué ocurre cuando queda poco margen del plan",
        ))),
        theme,
        width,
        popups,
    );
    if let Some(reserve) = keep_in_reserve(ui, snapshot, theme) {
        limits.push(reserve);
    } else {
        // Fallback if only one of the two reserve settings exists in the snapshot.
        push_row(
            &mut limits,
            s,
            ui,
            snapshot,
            MIN_SESSION,
            None,
            None,
            theme,
            width,
            popups,
        );
        push_row(
            &mut limits,
            s,
            ui,
            snapshot,
            MIN_WEEKLY,
            None,
            None,
            theme,
            width,
            popups,
        );
    }
    push_row(
        &mut limits,
        s,
        ui,
        snapshot,
        AUTO_CONTINUE,
        Some(language::desktop(
            "Continue after a limit resets",
            "Continuar al reiniciarse un límite",
        )),
        Some(Some(language::desktop(
            "Schedules a continue just after the reset, even when you're away",
            "Programa continuar justo tras el reinicio, aunque no estés",
        ))),
        theme,
        width,
        popups,
    );
    if let Some(view) = visible_setting(snapshot, CONTINUE_MAX) {
        limits.extend(continues_row(ui, snapshot, view, theme));
    }
    if !limits.is_empty() {
        out.push(titled(
            language::desktop("Usage limits", "Límites de uso"),
            field::group("sessions-limits", None, None, limits, theme),
            theme,
        ));
    }

    // 3. Recovery
    let mut recovery = vec![];
    if let Some(view) = visible_setting(snapshot, RECOVERY) {
        recovery.extend(segmented_row(
            ui,
            snapshot,
            view,
            language::desktop("Run recovery", "Ejecutar recuperación"),
            language::desktop(
                "For entries queued automatically",
                "Para entradas en cola automáticamente",
            ),
            &[
                (
                    "parallel".into(),
                    language::desktop("In parallel", "En paralelo").into(),
                ),
                (
                    "sequential".into(),
                    language::desktop("One at a time", "De una en una").into(),
                ),
            ],
            theme,
        ));
    }
    if let Some(view) = visible_setting(snapshot, CONTINUATION) {
        recovery.extend(segmented_row(
            ui,
            snapshot,
            view,
            language::desktop("After a usage wrap-up", "Tras cerrar por uso"),
            language::desktop("Where the work continues", "Dónde continúa el trabajo"),
            &[
                (
                    "same-thread".into(),
                    language::desktop("Same thread", "Mismo hilo").into(),
                ),
                (
                    "handoff".into(),
                    language::desktop("New thread", "Hilo nuevo").into(),
                ),
            ],
            theme,
        ));
    }
    if let Some(view) = visible_setting(snapshot, COLD_RESUME) {
        recovery.extend(segmented_row(
            ui,
            snapshot,
            view,
            language::desktop("After a long usage wait", "Tras una espera larga"),
            language::desktop(
                "Past a cold cache, reread the thread or hand off with a summary",
                "Con caché fría, releer el hilo o pasar a uno nuevo con resumen",
            ),
            &[
                (
                    "same-thread".into(),
                    language::desktop("Same thread", "Mismo hilo").into(),
                ),
                (
                    "handoff".into(),
                    language::desktop("New thread", "Hilo nuevo").into(),
                ),
            ],
            theme,
        ));
    }
    push_row(
        &mut recovery,
        s,
        ui,
        snapshot,
        COLD_AFTER,
        None,
        Some(None),
        theme,
        width,
        popups,
    );
    if let Some(view) = visible_setting(snapshot, COLD_TOKENS) {
        recovery.extend(cold_tokens_row(ui, snapshot, view, theme));
    }
    if !recovery.is_empty() {
        out.push(titled(
            language::desktop("Recovery", "Recuperación"),
            field::group("sessions-recovery", None, None, recovery, theme),
            theme,
        ));
    }

    // Any future server setting under `sessions` still appears below.
    let rest: Vec<&SettingView> = super::pages::page_rows(snapshot, "sessions")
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
        out.push(field::group("sessions-more", None, None, rows, theme));
    }
    out
}

fn visible_setting<'a>(snapshot: &'a Snapshot, key: &str) -> Option<&'a SettingView> {
    snapshot.find(key).filter(|v| !v.hidden)
}

#[allow(clippy::too_many_arguments)]
fn push_row(
    out: &mut Vec<El>,
    s: &State,
    ui: &Ui,
    snapshot: &Snapshot,
    key: &str,
    label: Option<&str>,
    short: Option<Option<&str>>,
    theme: Theme,
    width: f32,
    popups: &mut Vec<El>,
) {
    if let Some(v) = visible_setting(snapshot, key) {
        out.extend(render::setting_row_custom(
            s.source.server(),
            ui,
            snapshot,
            v,
            label,
            short,
            theme,
            width,
            popups,
        ));
    }
}

/// Combines Session % and Weekly % reserve into a single "Keep in reserve" row.
fn keep_in_reserve(ui: &Ui, snapshot: &Snapshot, theme: Theme) -> Option<El> {
    let session = visible_setting(snapshot, MIN_SESSION)?;
    let weekly = visible_setting(snapshot, MIN_WEEKLY)?;
    let t = theme.palette();
    let control = row()
        .items_center()
        .gap(12.)
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(
                    text(language::desktop("Session", "Sesión"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                )
                .child(percent_stepper(session, theme)),
        )
        .child(
            row()
                .items_center()
                .gap(6.)
                .child(
                    text(language::desktop("Weekly", "Semanal"))
                        .font(type_::SMALL)
                        .color(t.ink_3),
                )
                .child(percent_stepper(weekly, theme)),
        );
    Some(
        field::SettingRow {
            key: &render::row_key(MIN_SESSION),
            label: language::desktop("Keep in reserve", "Mantener en reserva"),
            description: Some(language::desktop(
                "Automatic work waits while less than this is left",
                "El trabajo automático espera si queda menos margen",
            )),
            modified: session.modified() || weekly.modified(),
            applies: None,
            dependent: None,
            highlight: ui.hit.as_deref() == Some(MIN_SESSION)
                || ui.hit.as_deref() == Some(MIN_WEEKLY),
        }
        .build(control, false, t),
    )
}

fn percent_stepper(view: &SettingView, theme: Theme) -> El {
    let t = theme.palette();
    let (min, max) = match &view.kind {
        SettingKind::Integer { min, max, .. } => (*min, *max),
        _ => (0., 100.),
    };
    let current = number_value(view, min);
    let key = view.key.clone();
    field::number_field(
        &render::row_key(&view.key),
        &view.label,
        current,
        &labels::number(current, false),
        Some("%"),
        min,
        max,
        1.,
        t,
        move |s: &mut State, next| {
            let wire = SettingValue::Number(next).wire();
            s.settings.set(s.source.server_mut(), &key, &wire);
        },
    )
}

fn continues_row(ui: &Ui, snapshot: &Snapshot, view: &SettingView, theme: Theme) -> Vec<El> {
    let t = theme.palette();
    let (min, max) = match &view.kind {
        SettingKind::Integer { min, max, .. } => (*min, *max),
        _ => (1., 5.),
    };
    let current = number_value(view, min);
    let key = view.key.clone();
    let control = field::number_field(
        &render::row_key(&view.key),
        &view.label,
        current,
        &labels::number(current, false),
        None,
        min,
        max,
        1.,
        t,
        move |s: &mut State, next| {
            let wire = SettingValue::Number(next).wire();
            s.settings.set(s.source.server_mut(), &key, &wire);
        },
    );
    finish_row(
        ui,
        snapshot,
        view,
        &view.label,
        Some(language::desktop(
            "Then it stops and waits for you",
            "Después se detiene y espera",
        )),
        control,
        theme,
    )
}

fn cold_tokens_row(ui: &Ui, snapshot: &Snapshot, view: &SettingView, theme: Theme) -> Vec<El> {
    let t = theme.palette();
    let (min, max) = match &view.kind {
        SettingKind::Integer { min, max, .. } => (*min, *max),
        _ => (0., 2_000_000.),
    };
    let current = number_value(view, min);
    let key = view.key.clone();
    let shown = labels::number(current, true);
    let control = field::number_field(
        &render::row_key(&view.key),
        &view.label,
        current,
        &shown,
        Some("tokens"),
        min,
        max,
        16_384.,
        t,
        move |s: &mut State, next| {
            let wire = SettingValue::Number(next).wire();
            s.settings.set(s.source.server_mut(), &key, &wire);
        },
    );
    finish_row(ui, snapshot, view, &view.label, None, control, theme)
}

fn segmented_row(
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    label: &str,
    description: &str,
    choices: &[(String, String)],
    theme: Theme,
) -> Vec<El> {
    let t = theme.palette();
    let key = view.key.clone();
    let current = match (&view.value, &view.effective) {
        (SettingValue::Unset, Some(effective)) => effective.value.wire(),
        (value, _) => value.wire(),
    };
    let control = field::segmented(
        &render::row_key(&view.key),
        label,
        choices,
        &current,
        t,
        move |s: &mut State, value: &str| {
            s.settings.set(s.source.server_mut(), &key, value);
        },
    );
    finish_row(ui, snapshot, view, label, Some(description), control, theme)
}

fn finish_row(
    ui: &Ui,
    snapshot: &Snapshot,
    view: &SettingView,
    label: &str,
    description: Option<&str>,
    control: El,
    theme: Theme,
) -> Vec<El> {
    let t = theme.palette();
    let applies = view.applies_at.map(labels::applies);
    let id = render::row_key(&view.key);
    let mut rows = vec![
        field::SettingRow {
            key: &id,
            label,
            description,
            modified: view.modified(),
            applies: applies.as_deref(),
            dependent: view.visible_when.as_ref().map(|_| view.visible(snapshot)),
            highlight: ui.hit.as_deref() == Some(view.key.as_str()),
        }
        .build(control, false, t),
    ];
    if let Some(error) = ui.errors.get(&view.key) {
        rows.push(field::inline_notice(&format!("{id}-error"), error, true, t));
    }
    rows
}

fn number_value(view: &SettingView, fallback: f64) -> f64 {
    match &view.value {
        SettingValue::Number(n) => *n,
        SettingValue::Unset => match &view.default {
            SettingValue::Number(n) => *n,
            _ => fallback,
        },
        _ => fallback,
    }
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
