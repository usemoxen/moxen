//! The experience screens: the first-run guide, the update flow, the
//! release notes, the doctor and the servers — all reading directly from
//! the app's own `ThreadSource` (live server in desktop, fixtures in stills).

use crate::State;

pub mod changelog;
pub mod doctor;
pub mod onboarding;
pub mod servers;
pub mod update;

/// Everything the experience screens carry between frames.
#[derive(Default)]
pub struct Ui {
    /// Whether each screen stands open.
    pub onboarding_open: bool,
    pub update_open: bool,
    pub changelog_open: bool,
    pub doctor_open: bool,
    pub servers_open: bool,
    /// The onboarding step, 0-based.
    pub step: usize,
    /// The project the guide picked.
    pub project: Option<String>,
    /// The update state the stills ask for (available|running|failed|busy).
    pub update_state: Option<String>,
    /// The servers screen's pair-with-a-server drafts.
    pub pair_address: rune::TextEdit,
    pub pair_code: rune::TextEdit,
    /// The line the last action left.
    pub notice: Option<String>,
}

/// Open the onboarding guide at a step.
pub fn open_onboarding(s: &mut State, step: Option<&str>) {
    s.experience.onboarding_open = true;
    s.experience.step = step
        .and_then(|raw| raw.parse::<usize>().ok())
        .unwrap_or(0)
        .min(onboarding::STEPS - 1);
}

/// Open the update modal, asking the server for the latest check.
pub fn open_update(s: &mut State, state: Option<&str>) {
    s.experience.update_open = true;
    s.experience.update_state = state.map(str::to_string);
    s.source.server_mut().read_updates();
}

/// Open the release notes.
pub fn open_changelog(s: &mut State) {
    s.experience.changelog_open = true;
}

/// Open the doctor, triggering a fresh diagnosis read from the server.
pub fn open_doctor(s: &mut State) {
    s.experience.doctor_open = true;
    s.source.server_mut().read_diagnosis();
}

/// Open the servers screen, reading live remote state from the server.
pub fn open_servers(s: &mut State) {
    s.experience.servers_open = true;
    s.source.server_mut().read_remote();
}

/// A step count in the guide's own words.
pub fn step_count(step: usize, total: usize) -> String {
    moxen_agent_data::language::fill(
        "guide.stepCount",
        &[
            ("{n}", &(step + 1).to_string()),
            ("{total}", &total.to_string()),
        ],
    )
}
