//! The experience screens: the first-run guide, the update flow, the
//! release notes, the doctor and the servers — each reading the data
//! crate's experience, update, records, diagnosis and remote answers,
//! never the live server.

use moxen_agent_data::mock::MockSource;

use crate::State;

pub mod changelog;
pub mod doctor;
pub mod onboarding;
pub mod servers;
pub mod update;

/// Everything the screens carry between frames. Each screen holds the
/// desktop's own mock answer store, seeded the way that screen reads;
/// the live server is never read.
pub struct Ui {
    /// The guide's source: a first run, the onboarding not completed.
    pub guide: MockSource,
    /// The doctor's source: records that need attention, diagnosed.
    pub doctor: MockSource,
    /// The update modal's source: an update mid-flight.
    pub update: MockSource,
    /// The servers screen's source: remote access, devices and pairing.
    pub servers: MockSource,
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

impl Default for Ui {
    fn default() -> Self {
        let case = |name: &str| {
            MockSource::with_experience(
                MockSource::new(),
                ["--mock-experience".to_string(), name.to_string()],
            )
        };
        let mut doctor = case("problems");
        moxen_agent_data::model::ThreadSource::read_diagnosis(&mut doctor);
        Self {
            guide: case("guide"),
            doctor,
            update: case("update"),
            servers: MockSource::new(),
            onboarding_open: false,
            update_open: false,
            changelog_open: false,
            doctor_open: false,
            servers_open: false,
            step: 0,
            project: None,
            update_state: None,
            pair_address: rune::TextEdit::default(),
            pair_code: rune::TextEdit::default(),
            notice: None,
        }
    }
}

/// Open the onboarding guide at a step (the snapshot run and whoever
/// wires the welcome later).
pub fn open_onboarding(s: &mut State, step: Option<&str>) {
    s.experience.onboarding_open = true;
    s.experience.step = step
        .and_then(|raw| raw.parse::<usize>().ok())
        .unwrap_or(0)
        .min(onboarding::STEPS - 1);
}

/// Open the update modal, with the state the stills ask for.
pub fn open_update(s: &mut State, state: Option<&str>) {
    s.experience.update_open = true;
    s.experience.update_state = state.map(str::to_string);
}

/// Open the release notes.
pub fn open_changelog(s: &mut State) {
    s.experience.changelog_open = true;
}

/// Open the doctor.
pub fn open_doctor(s: &mut State) {
    s.experience.doctor_open = true;
}

/// Open the servers screen.
pub fn open_servers(s: &mut State) {
    s.experience.servers_open = true;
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
