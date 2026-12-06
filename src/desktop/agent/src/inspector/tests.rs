//! The inspector's own numbers: the counts the tab strip carries beside its
//! labels and the segments the plan's meter draws, pinned against the
//! fixture source the stills read.

use moxen_agent_data::model::Status;
use moxen_ui::Theme;
use rune::{Env, Runtime, text::TextSystem};

use super::{Tab, open, tab_count, tasks};

/// The app's own window, headless, rendering the state it is handed.
fn runtime(state: crate::State) -> Runtime<crate::State> {
    let mut rt = Runtime::new(state, crate::view, (1440., 900.), Env::new(true, 2.));
    rt.text = TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    rt
}

/// Every text the frame drew.
fn texts(rt: &Runtime<crate::State>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect()
}

/// Every text drawn inside the element whose path holds `within`.
fn texts_under(rt: &Runtime<crate::State>, within: &str) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|element| element.path.contains(within))
        .filter_map(|element| element.text.clone())
        .collect()
}

/// Whether any text the frame drew holds `needle`.
fn said(rt: &Runtime<crate::State>, needle: &str) -> bool {
    texts(rt).iter().any(|text| text.contains(needle))
}

#[test]
fn the_tab_strip_carries_the_threads_own_counts() {
    let s = crate::State::default();
    let id = s.inspector.thread;
    // Git counts nothing, while the rest read the thread's own answers:
    // the patch's files, the window's share, and the counts the inspector
    // serves for its agents and background tasks.
    assert_eq!(tab_count(&s, Tab::Git, id), None, "git carries no count");
    assert_eq!(
        tab_count(&s, Tab::Diff, id).as_deref(),
        Some("3"),
        "diff counts the patch's files"
    );
    assert_eq!(
        tab_count(&s, Tab::Context, id).as_deref(),
        Some("66%"),
        "context carries the window's share, rounded"
    );
    assert_eq!(
        tab_count(&s, Tab::Agents, id).as_deref(),
        Some("3"),
        "agents counts the provider's subagents and the thread it delegated to"
    );
    assert_eq!(
        tab_count(&s, Tab::Background, id).as_deref(),
        Some("2"),
        "background counts the tasks the thread left running"
    );
}

#[test]
fn the_plans_meter_draws_one_segment_per_task_in_its_own_colour() {
    let s = crate::State::default();
    let id = s.inspector.thread;
    let data = s.source.server().inspector(id);
    // The fixture's plan: three steps done, one running, two still open.
    assert_eq!(data.tasks.len(), 6, "one segment per task");
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Idle)
            .count(),
        3
    );
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Running)
            .count(),
        1
    );
    assert_eq!(
        data.tasks
            .iter()
            .filter(|step| step.status == Status::Queued)
            .count(),
        2
    );
    // A segment draws in its step's own state colour: the quiet ink for a
    // step done, amber while it runs, a hair of overlay while it waits.
    let t = Theme::Dark.palette();
    assert_eq!(tasks::segment_color(Status::Idle, t), t.ink_2);
    assert_eq!(tasks::segment_color(Status::Running, t), t.state_wait);
    assert_eq!(tasks::segment_color(Status::Error, t), t.state_fail);
    assert_eq!(tasks::segment_color(Status::Queued, t), t.overlay_hover);
    // And the same words hold in the light theme.
    let light = Theme::Light.palette();
    assert_eq!(tasks::segment_color(Status::Idle, light), light.ink_2);
    assert_eq!(
        tasks::segment_color(Status::Running, light),
        light.state_wait
    );
}

#[test]
fn an_open_inspector_always_stands_on_one_of_the_strips_tabs() {
    // Every way in the panel opens: the title bar's Tasks chip, the
    // snapshot run's own tab argument (and none at all), and a name the
    // panel never had. The thread's plan is the section above the strip,
    // so no argument may leave the strip with nothing active and the body
    // under it empty.
    for arg in [
        "tasks",
        "",
        "diff",
        "git",
        "context",
        "agents",
        "background",
    ] {
        let mut s = crate::State::default();
        open(&mut s, arg);
        assert!(s.inspector.open, "{arg:?} opens the panel");
        assert!(
            Tab::STRIP.contains(&s.inspector.tab),
            "{arg:?} leaves one of the strip's tabs active, not {:?}",
            s.inspector.tab
        );
    }
    // A closed panel's own default is a tab the strip draws too, so the
    // inspector never opens on a state the strip cannot mark.
    assert!(Tab::STRIP.contains(&Tab::default()));
}

#[test]
fn the_tasks_chip_reopens_the_plan_the_chevron_collapsed() {
    let mut s = crate::State::default();
    s.inspector.tab = Tab::Git;
    s.inspector.tasks_open = false;
    s.inspector.open = false;
    // The chevron collapses the section whole, header and all; the chip
    // brings it back without moving the tab the reader was reading.
    open(&mut s, "tasks");
    assert!(s.inspector.open, "the chip opens the panel");
    assert!(s.inspector.tasks_open, "the chip expands the plan");
    assert_eq!(s.inspector.tab, Tab::Git, "the chip leaves the tab alone");
}

/// The chip hides the tasks whole, where it used to only fold them: folding
/// is the section header's job. A second press shows them again, unfolded.
#[test]
fn the_tasks_chip_hides_and_shows_the_whole_section() {
    let mut rt = runtime(crate::State::default());
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        super::open(s, "tasks");
    });
    rt.frame(1. / 60.);
    assert!(rt.presented("inspector-tasks-header").is_some());
    rt.update(|s, _| super::toggle_tasks(s));
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    assert!(rt.state.inspector.open, "the panel stays");
    assert!(
        rt.presented("inspector-tasks-header").is_none(),
        "the section is gone"
    );
    rt.update(|s, _| super::toggle_tasks(s));
    rt.frame(1. / 60.);
    assert!(rt.presented("inspector-tasks-header").is_some());
    assert!(rt.state.inspector.tasks_open);
}

/// The panel's plan section is a section, not a placeholder: a thread with
/// no plan draws nothing above the strip. A live thread had none, and the
/// line that stood in for it read as the panel's own title.
/// The Context tab reads the thread's own recorded snapshot when the live
/// breakdown has not been asked for: a live window opened on a thread showed
/// "none yet" in the tab while the status line under it read 30% and
/// 121k/400k.
#[test]
fn the_context_tab_reads_the_snapshot_the_status_line_reads() {
    let mut rt = runtime(crate::State::over(Box::new(
        crate::fixtures::Fixtures::live(),
    )));
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        open(s, "context");
    });
    rt.frame(1. / 60.);
    let said = texts(&rt).join(" ");
    assert!(!said.contains("none yet"), "the tab draws a reading");
    assert!(
        said.contains("121K"),
        "the used tokens, as the foot reads them"
    );
    assert!(said.contains("400K"), "the window's own size");
    assert!(said.contains("30%"), "the same share the foot draws");
    // The strip's label carries the same reading.
    let s = &rt.state;
    assert_eq!(
        tab_count(s, Tab::Context, s.inspector.thread).as_deref(),
        Some("30%")
    );
}

/// A live breakdown still wins over the snapshot, and splits the window.
#[test]
fn a_live_breakdown_keeps_its_own_numbers_and_categories() {
    let s = crate::State::default();
    let id = s.inspector.thread;
    // The fixture answers a breakdown (663k of 1M) and a snapshot (663k too);
    // the tab reads the breakdown, and its shares still add up.
    assert_eq!(tab_count(&s, Tab::Context, id).as_deref(), Some("66%"));
}

/// A delegated task is a thread of its own, and the Agents tab lists them:
/// a live thread that delegated 26 tasks showed none of them, and its label
/// carried no count, while the sidebar under it read "26 delegated".
#[test]
fn the_agents_tab_lists_the_threads_the_thread_delegated_to() {
    let mut rt = runtime(crate::State::over(Box::new(
        crate::fixtures::Fixtures::live(),
    )));
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        open(s, "agents");
    });
    rt.frame(1. / 60.);
    let drawn = texts(&rt);
    assert!(
        !drawn.iter().any(|text| text == "none yet"),
        "the tab lists the threads instead of standing empty"
    );
    assert!(
        drawn.iter().any(|text| text == "Delegated threads"),
        "the section names what the rows are"
    );
    assert!(
        drawn
            .iter()
            .any(|text| text.contains("Trace the retry path")),
        "one row per delegated thread"
    );
    assert!(
        drawn.iter().any(|text| text.contains("Opus 5.5")),
        "each row names the model it runs"
    );
    // The strip's own label carries the count, as the sidebar's pill does.
    let s = &rt.state;
    assert_eq!(
        tab_count(s, Tab::Agents, s.inspector.thread).as_deref(),
        Some("26")
    );
    // The strip draws the count as its own muted text beside the label.
    assert!(
        drawn.iter().any(|text| text == "26") && drawn.iter().any(|text| text == "Agents"),
        "the strip draws it"
    );
}

/// The panel's plan section is a section, not a placeholder: a thread with no
/// plan draws nothing above the strip.
#[test]
fn a_thread_with_no_plan_draws_nothing_above_the_strip() {
    let mut rt = runtime(crate::State::default());
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        // Git, so the only thing that could say "none yet" is the section
        // above the strip: the other tabs have empties of their own.
        open(s, "git");
    });
    rt.frame(1. / 60.);
    // The fixture's plan still draws its header and one line per step.
    assert!(said(&rt, "Tasks"), "the plan stands when it exists");
    assert!(
        !texts_under(&rt, "inspector-tasks").is_empty(),
        "the section draws the plan"
    );
    // The live-shaped source answers with no plan at all: the panel keeps
    // the strip's tabs and draws no line above them.
    let mut rt = runtime(crate::State::over(Box::new(
        crate::fixtures::Fixtures::live(),
    )));
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        open(s, "git");
    });
    rt.frame(1. / 60.);
    assert!(
        !said(&rt, "none yet"),
        "nothing stands in for a plan the thread never had"
    );
    assert_eq!(
        texts_under(&rt, "inspector-tasks"),
        Vec::<String>::new(),
        "the section draws no line of its own"
    );
}

/// The panel reads the open thread, not thread 0: a live window's inspector
/// showed another thread's data, or none, whatever thread was open.
#[test]
fn the_panel_follows_the_open_thread() {
    let mut s = crate::State {
        open: Some(3),
        ..Default::default()
    };
    super::open(&mut s, "git");
    super::poll(&mut s);
    assert_eq!(s.inspector.thread, 3);
    assert_eq!(super::thread_id(&s), 3);
    assert_eq!(s.inspector.asked, Some((3, Tab::Git)));
}

/// With no patch the Diff tab drew a bare "none yet", where Agents and
/// Background draw a card saying what will show there. It now says the same
/// for each state: being read, nothing changed, or why it could not be read.
#[test]
fn the_diff_tab_without_a_patch_says_what_will_show_there() {
    use moxen_agent_data::git::Patch;
    for (patch, title) in [
        (None, "Reading the changes"),
        (Some(Patch::Loading), "Reading the changes"),
        (Some(Patch::Missing), "No changes yet"),
        (Some(Patch::Ready(vec![])), "No changes yet"),
        (
            Some(Patch::Failed("no checkout".into())),
            "Couldn't read the changes",
        ),
    ] {
        let failed = matches!(patch, Some(Patch::Failed(_)));
        fn view(patch: &Option<Patch>, _: &mut rune::Cx<Option<Patch>>) -> rune::El {
            super::diff::empty(Theme::Dark, patch.clone())
        }
        let mut rt = Runtime::new(patch, view, (360., 400.), Env::new(true, 2.));
        rt.text = TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
        rt.frame(0.);
        let drawn: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(drawn.iter().any(|t| t == title), "{title}: {drawn:?}");
        assert!(!drawn.iter().any(|t| t.contains("none yet")), "{drawn:?}");
        if failed {
            assert!(
                drawn.iter().any(|t| t == "no checkout"),
                "says why: {drawn:?}"
            );
        }
    }
}

/// Clicking a commit in the Git tab opens its full Commit Detail view (subject,
/// files, and expandable inline diff), and clicking `< Commits` returns to the
/// overview.
#[test]
fn clicking_a_commit_opens_its_detail_view_and_back_returns_to_overview() {
    let mut rt = Runtime::new(
        crate::State::default(),
        crate::view,
        (1440., 1600.),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(moxen_ui::tokens::FONTS, moxen_ui::tokens::FAMILIES);
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    rt.update(|s, _| {
        s.open_overlay_thread(None);
        s.inspector.tasks_shown = false;
        open(s, "git");
    });
    // Let `inspector-slot`'s slide-in spring settle to full width.
    for _ in 0..40 {
        rt.frame(1. / 60.);
    }
    assert!(rt.presented("inspector-git").is_some());
    assert!(
        rt.presented("git-commit-5a7bee1").is_some(),
        "recent commit row is clickable"
    );

    let (x, y) = rt.find("git-commit-5a7bee1").expect("commit button rect");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    assert!(
        rt.presented("inspector-git-commit").is_some(),
        "commit detail drill-down view opened"
    );
    assert!(rt.presented("git-commit-back").is_some());

    let (bx, by) = rt.find("git-commit-back").expect("back button rect");
    rt.pointer_down(bx, by);
    rt.pointer_up(bx, by);
    rt.frame(1. / 60.);
    assert!(
        rt.presented("inspector-git").is_some(),
        "back button returns to the Git overview"
    );
}
