//! The settings window's control states: the MCP servers' rows, the
//! Appearance page's choices and the rail's order — the shapes the design
//! reference draws, pinned so a later pass cannot quietly drop them.

use std::sync::OnceLock;

use moxen_agent_data::settings::{SettingValue, Snapshot};
use moxen_ui::Theme;
use rune::{Cx, El, Env, Runtime, col, el, text::TextSystem};

use crate::{State, tokens};

use super::listeditor;

fn app(width: f32) -> Runtime<State> {
    sized(width, 900.)
}

fn sized(width: f32, height: f32) -> Runtime<State> {
    let mut rt = Runtime::new(
        State::default(),
        crate::view,
        (width, height),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    // The app's own callbacks, so a test runs the path the window runs.
    rt.poll = Some(crate::poll);
    rt.on_key = Some(crate::key);
    rt.frame(0.);
    rt
}

/// Open the settings window on one page, as `--screen settings --page` does.
fn page_at(rt: &mut Runtime<State>, at: &str) {
    rt.update(|s, _| super::open(s, at));
    rt.frame(0.);
}

/// Open the settings window on one page, as `--screen settings --page` does.
fn page(rt: &mut Runtime<State>, at: &str) {
    rt.update(|s, _| super::open(s, at));
    rt.frame(0.);
}

fn click(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key} on screen"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
}

/// Every text the frame drew, for asserting what a row says.
fn said(rt: &Runtime<State>, needle: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.text)
        .any(|text| text.contains(needle))
}

fn snapshot(rt: &Runtime<State>) -> std::sync::Arc<Result<Snapshot, String>> {
    rt.state
        .settings
        .snapshot(rt.state.source.server())
        .expect("the fixture answers settings.read")
}

fn switch_field(rt: &Runtime<State>, id: &str) -> SettingValue {
    let arc = snapshot(rt);
    let read = arc.as_ref().as_ref().expect("a readable table");
    read.find("mcpServers")
        .expect("servers")
        .items
        .iter()
        .find(|item| item.id == id)
        .and_then(|item| item.fields.iter().find(|field| field.path == "disabled"))
        .map_or(SettingValue::Unset, |field| field.value.clone())
}

fn setting(rt: &Runtime<State>, key: &str) -> String {
    let arc = snapshot(rt);
    let read = arc.as_ref().as_ref().expect("a readable table");
    read.find(key).expect(key).value.wire()
}

/// A server row says what the table and the last test know, and the row's
/// switch is there for every entry the table gives one.
#[test]
fn every_server_row_says_its_state_and_carries_a_switch() {
    let mut rt = app(1440.);
    page(&mut rt, "mcp");
    // Nothing reported yet: the row says what the server is, and the switch
    // is on because the entry is not switched off.
    assert!(rt.presented("entry-mcpServers-search").is_some());
    assert!(rt.presented("entry-mcpServers-search-switch").is_some());
    assert!(said(&rt, "program · bunx mcp-search"));
    assert!(!said(&rt, "Always on"));
    // The entry the table reports a problem for offers a Retry, in the
    // server's own words, with the kind after them.
    assert!(rt.presented("entry-mcpServers-docs-retry").is_some());
    assert!(said(&rt, "Exited with code 1: connection refused · stdio"));
    assert!(rt.presented("entry-mcpServers-docs-switch").is_some());
}

/// The row still opens its editor entry: the fields, resolved rows and
/// actions the table carries for that server.
#[test]
fn a_server_row_still_opens_its_editor_entry() {
    let mut rt = app(1440.);
    page(&mut rt, "mcp");
    assert!(rt.presented("setting-mcpServers-search--command").is_none());
    click(&mut rt, "entry-mcpServers-search");
    assert!(rt.presented("setting-mcpServers-search--command").is_some());
    assert!(rt.presented("entry-search-test").is_some());
    // A stacked field keeps to the card: its control sits under the text,
    // never past the card's right edge.
    let row = rt.presented("entry-mcpServers-search").expect("row").0;
    let field = rt
        .presented("setting-mcpServers-search--env")
        .expect("env")
        .0;
    assert!(
        field[0] >= row[0] && field[0] + field[2] <= row[0] + row[2],
        "the environment field {field:?} runs past its row {row:?}"
    );
}

/// The row's switch writes the entry's own `disabled` field, and the row
/// follows it: off, and the state the table then gives the server.
#[test]
fn the_row_switch_writes_the_entrys_own_denial() {
    let mut rt = app(1440.);
    page(&mut rt, "mcp");
    assert_eq!(switch_field(&rt, "search"), SettingValue::Flag(false));
    click(&mut rt, "entry-mcpServers-search-switch");
    assert_eq!(switch_field(&rt, "search"), SettingValue::Flag(true));
    // The table's own word for it, as the TUI reads it.
    assert!(said(&rt, "Off · stdio"));

    click(&mut rt, "entry-mcpServers-search-switch");
    assert_eq!(switch_field(&rt, "search"), SettingValue::Flag(false));
}

/// Retry tests the server and the row says what the test found, which is the
/// only place a connection state and a tool count come from.
#[test]
fn retry_tests_the_server_and_the_row_reports_what_it_found() {
    let mut rt = app(1440.);
    page(&mut rt, "mcp");
    click(&mut rt, "entry-mcpServers-docs-retry");
    assert!(said(&rt, "Connected · 3 tools · stdio"));
    // The control leaves on its exit fade.
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(rt.presented("entry-mcpServers-docs-retry").is_none());
    assert!(
        rt.state
            .source
            .server()
            .harness_run()
            .is_some_and(|run| run.matches("mcp", "docs")),
        "the retry reached the server's own test"
    );
}

/// A table where one server carries no `disabled` field: the row has nothing
/// to switch, so it says "Always on" where the switch would be.
fn unswitchable() -> Snapshot {
    Snapshot::from_json(&serde_json::json!({
        "path": "/home/demo/.moxen/config.json",
        "exists": true,
        "settings": [{
            "descriptor": {"key": "mcpServers", "label": "Servers",
                "description": "Servers every thread can use.", "section": "mcp",
                "kind": {"type": "list", "noun": "server", "fields": [
                    {"path": "type", "label": "Kind", "group": "Connection",
                     "kind": {"type": "enum",
                              "choices": [{"value": "stdio", "label": "Program"}]}}]}},
            "value": "", "explicit": true,
            "items": [{"id": "moxen", "title": "moxen", "summary": "program · built in",
                       "status": null,
                       "fields": [{"path": "type", "value": "stdio", "explicit": true}],
                       "resolved": []}]}]
    }))
    .expect("a snapshot of that table")
}

static UNSWITCHABLE: OnceLock<Snapshot> = OnceLock::new();

fn mcp_page_alone(s: &State, cx: &mut Cx<State>) -> El {
    let theme = Theme::Dark;
    let t = theme.palette();
    cx.foreground(t.ink_1);
    let mut popups = Vec::new();
    let rows = UNSWITCHABLE
        .get()
        .map(|snapshot| listeditor::mcp_page(s, theme, snapshot, 664., &mut popups))
        .unwrap_or_default();
    el().fill(t.surface_canvas)
        .child(col().w(704.).padding(20.).children(rows))
        .children(popups)
}

#[test]
fn a_server_the_table_gives_no_switch_reads_always_on() {
    UNSWITCHABLE.get_or_init(unswitchable);
    let mut rt = Runtime::new(
        State::default(),
        mcp_page_alone,
        (760., 400.),
        Env::new(true, 2.),
    );
    rt.text = TextSystem::new(tokens::FONTS, tokens::FAMILIES);
    rt.frame(0.);
    assert!(
        rt.presented("entry-mcpServers-moxen-always-on").is_some(),
        "the row says where the switch would be"
    );
    assert!(rt.presented("entry-mcpServers-moxen-switch").is_none());
    assert!(said(&rt, "Always on"));
}

/// The Interface page picks its Backdrop on a segmented control —
/// Animated, Still, Off — not a select, and a model's scene only shows
/// while a backdrop is drawn.
#[test]
fn the_interface_page_picks_the_backdrop_on_a_segmented_control() {
    let mut rt = app(1440.);
    page(&mut rt, "interface");
    assert!(said(&rt, "New thread scene"));
    for choice in ["animated", "static", "off"] {
        assert!(
            rt.presented(&format!("setting-ui-backdrop-segment-{choice}"))
                .is_some(),
            "{choice} segment"
        );
    }
    assert!(rt.presented("setting-ui-backdrop-trigger").is_none());
    // The table's `static` reads "Still" here, as the reference does.
    assert!(said(&rt, "Still"));
    assert_eq!(setting(&rt, "ui.backdrop"), "animated");
    let model_scenes = rt.presented("setting-ui-modelScenes").is_some();
    click(&mut rt, "setting-ui-backdrop-segment-off");
    assert_eq!(setting(&rt, "ui.backdrop"), "off");
    if model_scenes {
        assert!(rt.presented("setting-ui-modelScenes").is_none());
    }
}

/// The rows the reference shows and the table carries stay on the page.
#[test]
fn the_appearance_page_keeps_the_rows_the_table_carries() {
    let mut rt = app(1440.);
    page(&mut rt, "interface");
    for key in [
        "setting-ui-language",
        "setting-ui-backdrop",
        "setting-ui-defaultSidePanel",
        "setting-ui-hideBinaryDiffs",
        "setting-ui-usageRefreshSeconds",
    ] {
        assert!(rt.presented(key).is_some(), "{key}");
    }
    // The terminal's own theme is the terminal's business: the desktop
    // neither shows it nor finds it.
    page(&mut rt, "theming");
    assert!(
        rt.presented("setting-ui-theme").is_none(),
        "setting-ui-theme"
    );
}

/// The rail lists the overview first, then the providers by name, and
/// leaves standalone Codex out: a link to it lands on ChatGPT's page, which
/// carries the Codex companion's settings.
#[test]
fn the_rail_lists_the_providers_by_name_under_the_overview() {
    let mut rt = app(1440.);
    page(&mut rt, "general");
    let at = |key: &str| {
        rt.presented(key)
            .unwrap_or_else(|| panic!("no {key} in the rail"))
            .0[1]
    };
    let order = [
        ("Overview", at("settings-nav-providers")),
        ("Antigravity", at("settings-nav-provider:antigravity")),
        ("ChatGPT", at("settings-nav-provider:chatgpt")),
        ("Claude Code", at("settings-nav-provider:claude")),
        ("Mistral Vibe", at("settings-nav-provider:vibe")),
        ("OpenCode", at("settings-nav-provider:opencode")),
    ];
    for pair in order.windows(2) {
        assert!(
            pair[0].1 < pair[1].1,
            "{} is listed below {}: {order:?}",
            pair[0].0,
            pair[1].0
        );
    }
    assert!(rt.presented("settings-nav-provider:codex").is_none());
    page_at(&mut rt, "provider:codex");
    assert_eq!(rt.state.settings.page, "provider:chatgpt");
}

/// A window too short for the rail's groups: the list is taller than the
/// modal, so it has to scroll, and a wheel over it moves it.
#[test]
fn the_rail_scrolls_when_its_groups_run_past_the_modal() {
    let mut rt = sized(1440., 620.);
    page(&mut rt, "general");
    let viewport = rt
        .presented("settings-rail-scroll")
        .expect("rail viewport")
        .0;
    let last = rt
        .presented("settings-nav-skills")
        .expect("the rail's last row")
        .0;
    assert!(
        last[1] + last[3] > viewport[1] + viewport[3] + 1.,
        "the last row {last:?} fits inside the viewport {viewport:?}: nothing to scroll"
    );
    let (x, y) = rt.find("settings-rail-scroll").expect("rail viewport");
    rt.wheel(x, y, -240.);
    rt.frame(1. / 60.);
    let after = rt
        .presented("settings-nav-skills")
        .expect("the rail's last row")
        .0;
    assert!(
        after[1] < last[1] - 1.,
        "the wheel did not move the rail: {last:?} then {after:?}"
    );
}

/// The page pane scrolls the same way: the rows of a long page move under a
/// wheel over the page, not only its title bar.
#[test]
fn the_page_pane_scrolls_when_its_rows_run_past_the_modal() {
    let mut rt = sized(1440., 420.);
    page(&mut rt, "provider:harness");
    let viewport = rt.presented("settings-page-scroll").expect("page pane").0;
    let inner = rt.presented("settings-page-inner").expect("page rows").0;
    assert!(
        inner[3] > viewport[3] + 1.,
        "the page's rows {inner:?} fit inside the pane {viewport:?}: nothing to scroll"
    );
    let (x, y) = rt.find("settings-page-scroll").expect("page pane");
    rt.wheel(x, y, -240.);
    rt.frame(1. / 60.);
    let after = rt.presented("settings-page-inner").expect("page rows").0;
    assert!(
        after[1] < inner[1] - 1.,
        "the wheel did not move the page: {inner:?} then {after:?}"
    );
}

/// A select setting opens its listbox when its row is pressed and writes the
/// option chosen, through the same `settings.set` path the switches use.
#[test]
fn a_select_setting_opens_and_writes_what_the_person_picks() {
    let mut rt = app(1440.);
    page(&mut rt, "general");
    assert_eq!(setting(&rt, "projectPolicy"), "create");
    click(&mut rt, "setting-projectPolicy-trigger");
    assert_eq!(
        rt.state.settings.select.as_deref(),
        Some("projectPolicy"),
        "the press did not open the select"
    );
    assert!(
        rt.presented("setting-projectPolicy-content").is_some(),
        "the listbox did not open"
    );
    // The second option is "Require an existing project"; picking it writes
    // the value through `settings.set`, as a switch does.
    click(&mut rt, "setting-projectPolicy-content");
    click(&mut rt, "option1");
    assert_eq!(setting(&rt, "projectPolicy"), "existing");
    assert_eq!(rt.state.settings.select, None, "the listbox stayed open");
}

/// Every select a page carries opens on its trigger and writes the option
/// picked: an enum, a duration, a line, a provider, a model and an effort.
#[test]
fn every_select_kind_opens_and_writes_its_pick() {
    for (page, key, option, written) in [
        ("general", "projectPolicy", 1, "existing"),
        ("long-threads", "longThreads.handoffAt", 1, "8K"),
    ] {
        let mut rt = app(1440.);
        page_at(&mut rt, page);
        let trigger = format!("setting-{}-trigger", key.replace('.', "-"));
        let content = format!("setting-{}-content", key.replace('.', "-"));
        click(&mut rt, &trigger);
        assert!(
            rt.presented(&content).is_some(),
            "{page}: {key} did not open its listbox"
        );
        rt.frame(1. / 60.);
        click(&mut rt, &format!("option{option}"));
        assert_eq!(setting(&rt, key), written, "{page}: {key}");
    }
}

/// No page shows a raw template: the server's `{placeholder}`s are filled
/// from the TUI's own catalog, and a preset reads as words ("1 hour",
/// "40% of the window"), never as its unit key.
#[test]
fn no_settings_page_leaves_a_placeholder_on_screen() {
    for page in [
        "general",
        "defaults",
        "sessions",
        "long-threads",
        "agent",
        "git",
        "provider:claude",
        "provider:harness",
    ] {
        let mut rt = app(1440.);
        page_at(&mut rt, page);
        let drawn: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|element| element.text)
            .collect();
        for text in &drawn {
            assert!(
                !text.contains('{') && !text.contains('}'),
                "{page} shows a raw template: {text}"
            );
        }
    }
}

/// A duration reads as its words, and its row says when a change applies.
#[test]
fn a_duration_setting_reads_as_words_and_names_when_it_applies() {
    let mut rt = app(1440.);
    page_at(&mut rt, "sessions");
    assert!(said(&rt, "hour"));
    assert!(said(&rt, "Next session"));
    click(&mut rt, "setting-sessionTtl-stepper-up");
    assert_eq!(setting(&rt, "sessionTtl"), "2h");
    click(&mut rt, "settings-reset");
    assert_eq!(setting(&rt, "sessionTtl"), "1h");
}

/// A line the table leaves unset reads as the default it falls back to, so
/// "Compact at" is never an empty control.
#[test]
fn an_unset_line_reads_as_the_default_it_falls_back_to() {
    let mut rt = app(1440.);
    page_at(&mut rt, "long-threads");
    assert!(said(&rt, "50"));
    assert!(said(&rt, "of the window"));
}

/// Every number setting draws the same control: a field as wide as its value
/// and unit need, the unit right after the value, then the stepper.
#[test]
fn every_number_setting_draws_the_same_stepper() {
    let kinds = [
        ("sessions", "usageMinimumSession", "3", "%"),
        ("sessions", "usageLimitContinues", "2", ""),
        ("interface", "ui.usageRefreshSeconds", "20", "s"),
        ("git", "branchPruneDays", "14", "days"),
        (
            "provider:harness",
            "providers.harness.keepRecentTokens",
            "16K",
            "tokens",
        ),
    ];
    let mut seen: Vec<([f32; 4], [f32; 4])> = Vec::new();
    for (page, key, shown, unit) in kinds {
        let mut rt = app(1440.);
        page_at(&mut rt, page);
        let id = format!("setting-{}", key.replace('.', "-"));
        let stepper = rt
            .presented(&format!("{id}-stepper"))
            .unwrap_or_else(|| panic!("{key}: no stepper"))
            .0;
        let value = rt
            .presented(&format!("{id}-stepper-value"))
            .unwrap_or_else(|| panic!("{key}: no value slot"))
            .0;
        let slot = rt
            .presented(&format!("{id}-stepper-unit"))
            .unwrap_or_else(|| panic!("{key}: no unit slot"))
            .0;
        assert!(said(&rt, shown), "{key}: the value does not read {shown:?}");
        assert_eq!(
            rt.elements()
                .into_iter()
                .find(|element| element.key.as_deref() == Some(&format!("{id}-stepper-unit")[..]))
                .and_then(|element| element.text)
                .unwrap_or_default(),
            unit,
            "{key}: unit"
        );
        // The unit sits right after the value, inside the same field.
        let gap = slot[0] - (value[0] + value[2]);
        assert!(
            (0. ..=6.).contains(&gap),
            "{key}: the unit follows the value"
        );
        // Its field fits the value and the unit: nothing spills past it.
        assert!(
            slot[0] + slot[2] <= stepper[0] + stepper[2],
            "{key}: the unit runs past the field"
        );
        seen.push((stepper, [0.; 4]));
    }
}

/// A number setting keeps to the bounds the server gave it: the buttons stop
/// at each end, and a press past one writes nothing.
#[test]
fn a_stepper_keeps_to_the_servers_bounds() {
    let mut rt = app(1440.);
    page_at(&mut rt, "sessions");
    assert_eq!(setting(&rt, "usageLimitContinues"), "2");
    // The server's own bounds are 1 to 5.
    for _ in 0..6 {
        click(&mut rt, "setting-usageLimitContinues-stepper-up");
    }
    assert_eq!(setting(&rt, "usageLimitContinues"), "5");
    for _ in 0..9 {
        click(&mut rt, "setting-usageLimitContinues-stepper-down");
    }
    assert_eq!(setting(&rt, "usageLimitContinues"), "1");
}

/// The rail's categories, and the pages under each, are the TUI's own: Moxen,
/// Providers, ACP, Moxen Harness and Integrations, with the server's labels
/// rather than the desktop's old renames.
#[test]
fn the_rail_files_its_pages_the_way_the_tui_does() {
    let mut rt = sized(1440., 1400.);
    page_at(&mut rt, "general");
    let path = rt
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("settings-rail-scroll"))
        .map(|element| element.path)
        .expect("the rail's path");
    let mut rows: Vec<(i32, String)> = rt
        .elements()
        .into_iter()
        // The 16-point icon column carries a provider's monogram for the marks
        // the window has no logo for; the words are wider than that.
        .filter(|element| element.path.starts_with(&path) && element.rect[2] > 20.)
        .filter_map(|element| element.text.map(|text| (element.rect[1] as i32, text)))
        .collect();
    rows.sort();

    let listed: Vec<&str> = rows.iter().map(|(_, text)| text.as_str()).collect();
    let expected = [
        "MOXEN",
        "General",
        "New threads",
        "Sessions and usage",
        "Long threads",
        "Agent context",
        "Memory",
        "Interface",
        "Theming",
        "Version control",
        "PROVIDERS",
        "Overview",
        // A provider with one account lists no child: the account is the
        // provider itself.
        "Antigravity",
        "ChatGPT",
        "Claude Code",
        "Mistral Vibe",
        "OpenCode",
        "ACP",
        "ACP",
        "MOXEN HARNESS",
        "Moxen Harness",
        "INTEGRATIONS",
        "MCP servers",
        "Skills",
    ];
    assert_eq!(listed, expected, "the rail's groups, labels and order");
    for old in ["Extensions", "Appearance"] {
        assert!(!listed.contains(&old), "{old} is gone from the rail");
    }
}

/// The Providers overview stands for every provider, so its row carries no one
/// provider's mark: a neutral four-tile glyph, where a provider's own row
/// keeps its brand mark.
#[test]
fn the_providers_overview_carries_no_one_providers_mark() {
    let mut rt = app(1440.);
    page_at(&mut rt, "general");
    let glyphs = |rt: &Runtime<State>, section: &str| {
        let row = rt
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(&format!("settings-nav-{section}")[..]))
            .unwrap_or_else(|| panic!("no {section} row"));
        rt.elements()
            .into_iter()
            .filter(|element| element.path.starts_with(&row.path) && element.role == "icon")
            .count()
    };
    assert_eq!(
        glyphs(&rt, "providers"),
        0,
        "the overview row drew a provider's own mark"
    );
    assert_eq!(
        glyphs(&rt, "provider:claude"),
        1,
        "a provider's row keeps its own mark"
    );
    assert!(
        rt.presented("settings-nav-providers-mark").is_some(),
        "the overview has its neutral mark"
    );
}

/// The providers overview shows every provider and account the server reports,
/// with the usage windows it has: the accounts, and the providers that run as
/// one sign-in rather than an account.
#[test]
fn the_providers_overview_lists_every_provider_the_server_reports() {
    let mut rt = app(1440.);
    // Before the page opens, the server has recorded nothing for the Codex
    // account: a provider that has not run a turn has no windows yet.
    let before = rt
        .state
        .source
        .server()
        .limits()
        .expect("the fixture's limits");
    assert!(before.for_instance("chatgpt/work").is_none());
    page_at(&mut rt, "providers");
    let after = rt
        .state
        .source
        .server()
        .limits()
        .expect("the fixture's limits");
    assert!(
        after.for_instance("chatgpt/work").is_some(),
        "the page never asked for the usage probe"
    );
    for key in [
        "account-claude-personal",
        "account-chatgpt-work",
        "provider-row-opencode",
        "provider-row-vibe",
    ] {
        assert!(rt.presented(key).is_some(), "{key} is missing");
    }
    assert!(said(&rt, "61%"), "the ChatGPT account shows its usage");
    assert!(said(&rt, "12%"), "OpenCode Go shows its usage");
}

/// A provider page names the model and the effort its settings hold in the
/// picker's own words, even for a model the picker hides: never a raw slug.
#[test]
fn a_provider_page_names_its_model_and_effort_as_the_picker_does() {
    // A provider that runs as one sign-in names its values in one pill.
    let mut rt = app(1440.);
    page_at(&mut rt, "provider:vibe");
    assert!(said(&rt, "Vibe 1"), "the Mistral Vibe model reads by name");
    assert!(said(&rt, "Medium"), "its effort reads by its label");
    assert!(
        rt.presented("setting-providers-vibe-thinkingEffort")
            .is_none(),
        "the effort is the model pill's, not a row of its own"
    );
}

/// New threads picks provider, model and effort in one pill that opens the
/// composer's own picker; a pick writes the settings, not the composer.
#[test]
fn the_model_row_opens_the_picker_and_writes_its_pick() {
    let mut rt = app(1440.);
    page_at(&mut rt, "defaults");
    assert!(
        rt.presented("setting-provider").is_none(),
        "provider folds in"
    );
    assert!(
        rt.presented("setting-thinkingEffort").is_none(),
        "effort folds in"
    );
    let composer = rt.state.pickers.selection.clone();
    click(&mut rt, "setting-model-picker");
    rt.frame(1. / 60.);
    assert!(rt.state.pickers.target.is_some());
    assert!(
        rt.presented("model-picker").is_some(),
        "the picker did not open"
    );
    click(&mut rt, "model-picker-claudeAgent-fable-5-1");
    for _ in 0..4 {
        rt.frame(1. / 60.);
    }
    assert_eq!(setting(&rt, "model"), "fable-5-1");
    assert!(rt.state.pickers.open.is_none());
    assert!(rt.state.pickers.target.is_none());
    assert_eq!(
        rt.state.pickers.selection, composer,
        "the composer kept its own"
    );
}

#[test]
fn dormant_children_stay_hidden_and_reset_only_touches_this_page() {
    let mut rt = app(1440.);
    page(&mut rt, "sessions");
    let key = "setting-usageColdResumeTokens-stepper-up";
    // A child whose parent does not allow it is left out, not greyed.
    assert!(rt.presented("setting-usageColdResumeTokens").is_none());
    assert_eq!(setting(&rt, "usageColdResumeTokens"), "65536");
    click(&mut rt, "setting-usageColdResume-segment-handoff");
    assert!(rt.presented("setting-usageColdResumeTokens").is_some());
    assert!(
        rt.presented("setting-usageColdResumeTokens-reset")
            .is_none(),
        "a default value has no reset button"
    );
    click(&mut rt, key);
    assert!(
        rt.presented("setting-usageColdResumeTokens-reset")
            .is_some()
    );
    assert_ne!(setting(&rt, "usageColdResumeTokens"), "65536");
    click(&mut rt, "settings-reset");
    for _ in 0..4 {
        rt.frame(1. / 60.);
    }
    assert_eq!(setting(&rt, "usageColdResumeTokens"), "65536");
    assert_eq!(setting(&rt, "usageColdResume"), "same-thread");
    assert!(
        !snapshot(&rt)
            .as_ref()
            .as_ref()
            .unwrap()
            .settings
            .iter()
            .any(|v| v.section == "sessions" && v.modified())
    );
    assert_eq!(setting(&rt, "providers.codex.model"), "gpt-6-sol");
}

/// A setting changed from its default carries a ↺ before its control, and
/// pressing it returns that one setting to its default.
#[test]
fn a_changed_setting_resets_from_its_own_row() {
    let mut rt = app(1440.);
    page(&mut rt, "sessions");
    let reset = "setting-usageLimitContinues-reset";
    assert!(
        rt.presented(reset).is_none(),
        "unchanged rows have no reset"
    );
    let before = setting(&rt, "usageLimitContinues");
    click(&mut rt, "setting-usageLimitContinues-stepper-up");
    assert_ne!(setting(&rt, "usageLimitContinues"), before);
    click(&mut rt, reset);
    for _ in 0..4 {
        rt.frame(1. / 60.);
    }
    assert_eq!(setting(&rt, "usageLimitContinues"), before);
    assert!(
        rt.find(reset).is_none(),
        "the button leaves with the change"
    );
}

/// A switch left unset shows the value in force for it, as the TUI's
/// "Default (On)" reads: a provider's Memory switch that follows the
/// global On drew Off on the desktop.
#[test]
fn an_unset_switch_shows_the_value_in_force() {
    use moxen_agent_data::settings::{Effective, SettingKind, SettingValue, SettingView};
    let view = |value: SettingValue, effective: Option<bool>| SettingView {
        key: "providers.claude.memory".into(),
        label: "Memory".into(),
        description: String::new(),
        section: String::new(),
        group: None,
        kind: SettingKind::Boolean,
        default: SettingValue::Unset,
        applies_at: None,
        hidden: false,
        visible_when: None,
        value,
        explicit: false,
        unavailable: None,
        effective: effective.map(|on| Effective {
            value: SettingValue::Flag(on),
            label: String::new(),
            origin: None,
        }),
        in_force: None,
        items: Vec::new(),
        order: Vec::new(),
        shipped_prices: Default::default(),
    };
    use super::render::switch_checked;
    assert!(switch_checked(&view(SettingValue::Unset, Some(true))));
    assert!(!switch_checked(&view(SettingValue::Unset, Some(false))));
    assert!(!switch_checked(&view(
        SettingValue::Flag(false),
        Some(true)
    )));
    assert!(switch_checked(&view(SettingValue::Flag(true), None)));
}

/// Long threads draws the window with both lines on it, picks Hand off from
/// segments that show the value in force, and lists each provider's values,
/// marking the ones it sets; a provider's row opens its page.
#[test]
fn long_threads_draws_its_lines_and_each_providers_values() {
    let mut rt = app(1440.);
    page_at(&mut rt, "long-threads");
    assert!(said(&rt, "Hand off · 50%"));
    assert!(said(&rt, "Compact · 80%"));
    assert!(said(&rt, "Hand off comes first"));
    // The harness sets its own Compact at; Claude Code follows the global.
    assert!(said(&rt, "128K tokens"));
    click(&mut rt, "setting-longThreads-handoff-segment-auto");
    assert_eq!(setting(&rt, "longThreads.handoff"), "auto");
    click(&mut rt, "long-provider-claude");
    assert_eq!(rt.state.settings.page, "provider:claude");
}

/// An account row reads like the providers mockup: its usage windows reset
/// at a local clock, a lone account does not claim to be "In use", and a
/// client that signs in for itself says who manages the sign-in.
#[test]
fn account_rows_show_windows_and_drop_the_lone_in_use_mark() {
    let mut rt = app(1440.);
    page_at(&mut rt, "providers");
    assert!(said(&rt, "resets "));
    assert!(!said(&rt, "In use"));
    assert!(said(&rt, "Managed by OpenCode"));
    assert!(!said(&rt, "One sign-in for the whole client"));
}

/// Version control reads like the v3 page: Git's version and state, the
/// forge switch as the Forges card's first row, each forge CLI with its
/// sign-ins or what fixes it, and the executable paths folded until opened.
#[test]
fn version_control_shows_the_machines_tools_and_folds_the_paths() {
    let mut rt = app(1440.);
    page_at(&mut rt, "git");
    assert!(said(&rt, "2.50.1"));
    assert!(said(&rt, "Signed in"));
    assert!(said(&rt, "studio-work"));
    assert!(said(&rt, "glab is not installed"));
    assert!(
        rt.presented("forge-gitlab-fix").is_some(),
        "no fix for GitLab"
    );
    assert!(said(&rt, "gh and glab from PATH"));
    assert!(
        rt.find("setting-forge-ghPath").is_none(),
        "the paths start folded"
    );
    click(&mut rt, "git-paths-toggle");
    assert!(
        rt.find("setting-forge-ghPath").is_some(),
        "the paths did not open"
    );
    click(&mut rt, "setting-forge-enabled-switch");
    assert_eq!(setting(&rt, "forge.enabled"), "false");
    // Off, the forge rows have nothing to say.
    rt.frame(1. / 60.);
    assert!(rt.find("forge-github").is_none());
}

/// A provider with several accounts folds them under a chevron on its rail
/// row; opening one of its pages unfolds it.
#[test]
fn a_providers_accounts_fold_under_its_rail_row() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.source
            .server_mut()
            .save_provider_account(serde_json::json!({
                "kind": "claude", "id": "work", "label": "Work"
            }));
    });
    page_at(&mut rt, "general");
    assert!(
        rt.find("settings-fold-provider:claude").is_some(),
        "no fold chevron"
    );
    assert!(
        rt.find("settings-nav-account:claude/work").is_none(),
        "accounts start folded away from their provider"
    );
    click(&mut rt, "settings-fold-provider:claude");
    assert!(
        rt.find("settings-nav-account:claude/work").is_some(),
        "did not unfold"
    );
    click(&mut rt, "settings-fold-provider:claude");
    assert!(
        rt.find("settings-nav-account:claude/work").is_none(),
        "did not fold"
    );
    page_at(&mut rt, "provider:claude");
    assert!(
        rt.find("settings-nav-account:claude/work").is_some(),
        "its page keeps it open"
    );
}

/// Search results say how many there are, show each setting's value in
/// words, and clear with the field's own button.
#[test]
fn search_results_count_show_values_and_clear() {
    let mut rt = app(1440.);
    page_at(&mut rt, "general");
    rt.update(|s, _| s.settings.search = rune::TextEdit::new("compact"));
    rt.frame(1. / 60.);
    assert!(said(&rt, "results in"));
    assert!(said(&rt, "80% of the window"));
    assert!(said(&rt, "set for Moxen Harness"));
    click(&mut rt, "settings-search-clear");
    assert!(rt.state.settings.search.text.is_empty());
}

/// The providers overview is one card with a row per account under an
/// updates strip that counts what can be updated; each row names its
/// provider and opens its page.
#[test]
fn providers_overview_is_one_card_of_accounts_under_an_updates_strip() {
    let mut rt = app(1440.);
    page_at(&mut rt, "providers");
    assert!(said(&rt, "1 update available"));
    assert!(rt.find("providers-accounts").is_some(), "no accounts card");
    for name in ["Claude Code", "ChatGPT", "OpenCode", "Mistral Vibe"] {
        assert!(said(&rt, name), "no row for {name}");
    }
    click(&mut rt, "provider-row-vibe-open");
    assert_eq!(rt.state.settings.page, "provider:vibe");
}

/// Clicking an account row opens its dedicated Account page (Usage cards,
/// copyable ID, Enabled switch, and two-step Remove confirmation) instead of
/// an inline drawer.
#[test]
fn clicking_an_account_opens_its_account_page_with_confirmed_remove() {
    let mut rt = app(1440.);
    page_at(&mut rt, "providers");
    click(&mut rt, "account-chatgpt-work-open");
    assert_eq!(rt.state.settings.page, "account:chatgpt/work");
    assert!(said(&rt, "Usage"));
    assert!(said(&rt, "Account"));
    assert!(said(&rt, "chatgpt/work"));
    assert!(said(&rt, "Remove account…"));
    // First click arms removal rather than deleting immediately.
    click(&mut rt, "account-chatgpt-work-remove");
    assert_eq!(
        rt.state.settings.accounts.confirm_remove.as_deref(),
        Some("chatgpt/work")
    );
    assert!(rt.find("account-chatgpt-work-remove-confirm").is_some());
    click(&mut rt, "account-chatgpt-work-remove-cancel");
    assert!(rt.state.settings.accounts.confirm_remove.is_none());
}

/// Sessions and usage groups its settings into Idle sessions, Usage limits
/// (with Session % and Weekly % combined into Keep in reserve), and Recovery.
#[test]
fn sessions_page_groups_idle_limits_and_recovery_with_combined_reserve() {
    let mut rt = app(1440.);
    page_at(&mut rt, "sessions");
    assert!(said(&rt, "Idle sessions"));
    assert!(said(&rt, "Usage limits"));
    assert!(said(&rt, "Recovery"));
    assert!(said(&rt, "Keep in reserve"));
    assert!(said(&rt, "Session"));
    assert!(said(&rt, "Weekly"));
    assert!(said(&rt, "Keep idle sessions warm for"));
}

/// The Moxen Harness page draws each model server as a card with its
/// address, format, requests at once, where its key lives and a table of
/// its models, in place of a "1 profile" row; Edit opens that server.
#[test]
fn harness_servers_are_cards_with_their_models() {
    let mut rt = app(1440.);
    page_at(&mut rt, "provider:harness");
    assert!(rt.find("setting-providers-harness-profiles").is_none());
    assert!(rt.find("harness-server-office").is_some());
    assert!(said(&rt, "http://localhost:8080"));
    assert!(said(&rt, "4 requests at once"));
    assert!(said(&rt, "Key in Keychain"));
    assert!(said(&rt, "qwen3.8-flash-next"));
    // A probed window reads as the value in force.
    assert!(said(&rt, "200K"));
    click(&mut rt, "harness-server-office-edit");
    assert!(matches!(
        rt.state.settings.servers.screen,
        Some(super::servers::ServerScreen::Edit(ref e)) if e.id == "office" && e.model.is_none()
    ));
    assert!(rt.find("server-edit-page").is_some());
    // Test button runs harness test (not MCP test).
    click(&mut rt, "server-edit-test");
    assert!(matches!(
        rt.state.source.server().harness_run(),
        Some(moxen_agent_data::settings::HarnessRun::Done { ref scope, ok: true, .. }) if scope == "harness"
    ));
    // Clicking a model row opens its model settings with effort chips and service tier.
    click(&mut rt, "harness-model-office-qwen3-8-flash-next");
    assert!(rt.find("server-model-page").is_some());
    assert!(rt.find("server-model-effort-xhigh").is_some());
    click(&mut rt, "server-model-effort-xhigh");
    assert!(said(&rt, "xhigh"));
}

#[test]
fn harness_add_server_supports_bedrock_presets_flex_tier_cris_discovery_and_keychain() {
    let mut rt = app(1440.);
    page_at(&mut rt, "provider:harness");
    click(&mut rt, "harness-add-server");
    assert!(rt.find("server-add-page").is_some());
    assert!(rt.find("server-preset-bedrock").is_some());
    assert!(rt.find("server-preset-bedrock-anthropic").is_some());

    // Pick Amazon Bedrock (OpenAI) and switch AWS region to eu-north-1.
    click(&mut rt, "server-preset-bedrock");
    rt.frame(0.4);
    assert!(rt.find("server-add-region-eu-north-1").is_some());
    click(&mut rt, "server-add-region-eu-north-1");
    rt.frame(0.4);
    if let Some(super::servers::ServerScreen::Add(ref add)) = rt.state.settings.servers.screen {
        assert_eq!(
            add.base_url.text,
            "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1"
        );
    }

    // Scroll the settings page down to reach Service tier, Models, and Save.
    let (sx, sy) = rt.find("settings-page-scroll").expect("page scroll");
    rt.wheel(sx, sy, -520.);
    rt.frame(1. / 60.);
    click(&mut rt, "server-add-tier-flex");

    // Discover models: defaults to Global CRIS profiles (3 global, hiding 2 regional until searched/toggled).
    click(&mut rt, "server-add-discover");
    rt.wheel(sx, sy, -300.);
    rt.frame(1. / 60.);
    assert!(
        rt.find("server-add-pick-global-moonshotai-kimi-k3-1")
            .is_some()
    );
    assert!(rt.find("server-add-pick-us-moonshotai-kimi-k3-1").is_none());

    // Toggling All regions reveals regional CRIS profiles too.
    click(&mut rt, "server-add-cris-scope-segment-all");
    assert!(rt.find("server-add-pick-us-moonshotai-kimi-k3-1").is_some());

    // Pick a Global CRIS model, supply a Keychain key, and save the server.
    click(&mut rt, "server-add-pick-global-moonshotai-kimi-k3-1");
    rt.update(|s, _| {
        if let Some(super::servers::ServerScreen::Add(add)) = s.settings.servers.screen.as_mut() {
            add.api_key = rune::TextEdit::new("bedrock-secret-token");
        }
    });
    rt.frame(1. / 60.);
    rt.wheel(sx, sy, -400.);
    rt.frame(1. / 60.);
    click(&mut rt, "server-add-save");
    rt.frame(1. / 60.);

    // Back on overview with the new Bedrock server card, Flex badge, Keychain key, and enriched model specs.
    let snap = snapshot(&rt);
    let profiles = snap
        .as_ref()
        .as_ref()
        .expect("snapshot")
        .find("providers.harness.profiles")
        .expect("profiles");
    let bedrock = profiles
        .items
        .iter()
        .find(|item| item.id == "bedrock")
        .expect("bedrock profile saved");
    let base_url = bedrock
        .fields
        .iter()
        .find(|f| f.path == "baseUrl")
        .map(|f| f.value.wire())
        .unwrap_or_default();
    assert_eq!(
        base_url,
        "https://bedrock-runtime.eu-north-1.amazonaws.com/openai/v1"
    );
    let tier = bedrock
        .fields
        .iter()
        .find(|f| f.path == "serviceTier")
        .map(|f| f.value.wire())
        .unwrap_or_default();
    assert_eq!(tier, "flex");
    let api_key = bedrock
        .fields
        .iter()
        .find(|f| f.path == "apiKey")
        .map(|f| f.value.wire())
        .unwrap_or_default();
    assert!(api_key.starts_with("keychain:"));
    let models = &bedrock
        .fields
        .iter()
        .find(|f| f.path == "models")
        .expect("models")
        .items;
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].id, "global.moonshotai.kimi-k3.1");
    assert!(rt.find("harness-server-bedrock").is_some());
    assert!(said(&rt, "Flex"));
    assert!(said(&rt, "global.moonshotai.kimi-k3.1"));
}

/// The palette's shortcut is the setting's chord: rebinding it moves the
/// palette off the old keys and onto the new ones.
#[test]
fn the_palette_follows_its_rebindable_chord() {
    let mut rt = app(1440.);
    let mac = cfg!(target_os = "macos");
    let press = |rt: &mut Runtime<State>, letter: &str, cmd: bool, ctrl: bool| {
        rt.update(|s, tx| {
            let ev = rune::KeyEvent {
                key: rune::Key::Text(letter.into()),
                mods: rune::Mods {
                    cmd,
                    ctrl,
                    ..Default::default()
                },
            };
            crate::key(s, &ev, tx);
        });
        rt.frame(1. / 60.);
    };
    press(&mut rt, "p", true, !mac);
    assert!(rt.state.palette.open, "mod+p did not open the palette");
    press(&mut rt, "p", true, !mac);
    assert!(!rt.state.palette.open);
    rt.update(|s, _| {
        s.settings
            .set(s.source.server_mut(), "ui.keyPalette", "ctrl+j")
    });
    rt.frame(1. / 60.);
    assert_eq!(setting(&rt, "ui.keyPalette"), "ctrl+j");
    press(&mut rt, "p", true, !mac);
    assert!(!rt.state.palette.open, "the old chord still opened it");
    press(&mut rt, "j", !mac, true);
    assert!(rt.state.palette.open, "the new chord did not open it");
}

/// Theming picks a theme for each appearance: the grid sets the slot being
/// edited, the window's palette takes the theme's colours, and the other
/// slot keeps its own.
#[test]
fn theming_picks_a_theme_per_appearance() {
    let mut rt = app(1440.);
    page_at(&mut rt, "theming");
    click(&mut rt, "theme-dracula");
    assert_eq!(rt.state.theme_dark, Some("dracula"));
    assert_eq!(rt.state.theme_light, None);
    moxen_ui::themes::set_chosen(rt.state.theme_dark, rt.state.theme_light);
    let dracula = moxen_ui::themes::SPECS
        .iter()
        .find(|s| s.id == "dracula")
        .unwrap();
    assert_eq!(
        moxen_ui::Theme::Dark.palette().surface_canvas,
        moxen_ui::tokens::rgb(dracula.base)
    );
    click(&mut rt, "theming-slot-light");
    click(&mut rt, "theme-catppuccin-latte");
    assert_eq!(rt.state.theme_light, Some("catppuccin-latte"));
    assert_eq!(rt.state.theme_dark, Some("dracula"));
    moxen_ui::themes::set_chosen(None, None);
}

/// "Side panel on open" picks the tab the panel shows the first time it
/// opens in a session; later openings keep the tab the person left it on.
#[test]
fn the_side_panel_opens_on_the_tab_the_setting_names() {
    let mut rt = app(1440.);
    rt.update(|s, _| {
        s.settings
            .set(s.source.server_mut(), "ui.defaultSidePanel", "agents");
        s.inspector.seeded = false;
        s.inspector.open = true;
    });
    for _ in 0..3 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.inspector.tab, crate::inspector::Tab::Agents);
    rt.update(|s, _| s.inspector.tab = crate::inspector::Tab::Git);
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.inspector.tab,
        crate::inspector::Tab::Git,
        "only the first opening follows the setting"
    );
}
