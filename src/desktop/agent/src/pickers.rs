//! The composer's pickers: the model (with effort), the mode and the
//! permissions. Each opens from its chip on the composer, above the field, and
//! answers the same keys (see [`moxen_ui::popover`]).

use std::sync::Arc;

use moxen_agent_data::{
    catalog::{self, Catalog, CatalogState, ModelInfo, Provider, Selection},
    composer_menu::Inventory,
    model::{INTERACTION_MODES, ThreadId, ThreadSource},
    usage::{self, LimitsData},
};
use moxen_ui::{
    Palette, Theme, icons,
    popover::{Item, Menu, Nav, Tone},
    tokens::{radius, type_},
};
use rune::{Align, Color, El, Side, TextEdit, auto_grow, col, el, icon, row, text, text_input};

use crate::{glyphs, look, slash, state::State, words};

pub const MODEL_CHIP: &str = "chip-model";
pub const MODE_CHIP: &str = "chip-mode";
pub const PERMISSION_CHIP: &str = "chip-permission";

/// The model picker's search mark: the prototype leads its picker with a grid
/// of tiles, the catalog it searches rather than a field of text.
const GRID: rune::Icon = rune::Icon {
    name: "grid",
    view: 24.0,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><rect x="3.6" y="3.6" width="6.8" height="6.8" rx="1.8"/><rect x="13.6" y="3.6" width="6.8" height="6.8" rx="1.8"/><rect x="3.6" y="13.6" width="6.8" height="6.8" rx="1.8"/><rect x="13.6" y="13.6" width="6.8" height="6.8" rx="1.8"/></g>"#,
};

/// How far a research turn goes: one researcher, or the orchestrated run whose
/// plan card and panes this feature is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Single,
    Multiple,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => words::own("Single", "Simple"),
            Self::Multiple => words::own("Multiple", "Múltiple"),
        }
    }

    /// What the row says beside its name: whether the thread's view changes.
    pub fn note(self) -> &'static str {
        match self {
            Self::Single => words::own("1 researcher", "1 investigador"),
            Self::Multiple => words::own("Full team", "Equipo completo"),
        }
    }
}

/// The model picker's provider rail: wide enough for "Antigravity (Default)"
/// and "Amazon AWS Bedrock" without cutting them short.
const RAIL_W: f32 = 196.;

/// Which picker is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Model,
    Effort,
    Mode,
    Permission,
}

impl Kind {
    pub fn from_flag(flag: Option<&str>) -> Self {
        match flag {
            Some("effort") => Self::Effort,
            Some("mode") => Self::Mode,
            Some("permission") => Self::Permission,
            _ => Self::Model,
        }
    }
}

/// A settings row the model picker writes to instead of the composer: the
/// keys its picks land in, which providers it offers, and the row it hangs
/// from.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingTarget {
    pub model_key: String,
    pub effort_key: Option<String>,
    /// Where the chosen provider's instance is written, when the row picks
    /// the provider too (New threads, Prompt improver).
    pub provider_key: Option<String>,
    /// The provider drivers it offers; empty offers every one.
    pub kinds: Vec<String>,
    /// The key of the control the popover anchors to.
    pub anchor: String,
}

/// The composer's choices and which picker is open.
pub struct Pickers {
    catalog: Arc<Catalog>,
    limits: Option<Arc<LimitsData>>,
    catalog_error: Option<String>,
    pub selection: Selection,
    pub mode: usize,
    /// Research is the one mode with a size: a single researcher, or the
    /// orchestrated run. Only the run changes the view.
    pub research_scope: Scope,
    pub permission: usize,
    pub open: Option<Kind>,
    pub cursor: usize,
    pub query: TextEdit,
    /// Active provider filter in the model picker's left siderail (`None` = All).
    pub model_provider: Option<String>,
    pub edit: TextEdit,
    pub slash: slash::Slash,
    /// A tool approval waits, so Full access is out of reach until it is
    /// answered.
    pub approval_pending: bool,
    pub notice: Option<String>,
    /// The thread the composer is showing, while one is open. Its own mode,
    /// model, effort and permissions stand in the chips, and a new draft's
    /// defaults only for a thread that is not there yet (`LOCAL-079`).
    follows: Option<Followed>,
    /// A settings row the open model picker serves, and the composer's own
    /// selection, put aside until it closes.
    pub target: Option<SettingTarget>,
    stash: Option<Selection>,
}

/// An open thread's own composer values, as the source last reported them.
/// They are kept beside the composer's choice so a value the server changes
/// shows up, while a choice the person just made stands until it does.
#[derive(Clone, PartialEq, Eq)]
struct Followed {
    thread: ThreadId,
    interaction: String,
    runtime: String,
    selection: Selection,
}

impl Pickers {
    /// Reads the catalog, the plan limits and the skill inventory from the
    /// app's own source, so the composer and the palette share one server.
    pub fn new(source: &dyn ThreadSource) -> Self {
        let (catalog, catalog_error) = read(source);
        let selection = first_choice(source, &catalog);
        Self {
            slash: slash::Slash::new(inventory(source, &selection)),
            catalog,
            limits: source.limits(),
            catalog_error,
            selection,
            mode: 0,
            research_scope: Scope::Multiple,
            permission: 1,
            open: None,
            cursor: 0,
            query: TextEdit::default(),
            model_provider: None,
            edit: TextEdit::default(),
            approval_pending: false,
            notice: None,
            follows: None,
            target: None,
            stash: None,
        }
    }

    pub fn catalog(&self) -> &moxen_agent_data::catalog::Catalog {
        &self.catalog
    }

    /// Reads the catalog again once the source has it: a live connection
    /// answers after the window is already up, and the composer's model,
    /// effort and mode menus are empty until it does. Keeps the choice the
    /// person made when the server still offers it, and says whether
    /// anything moved so the frame can skip the redraw.
    pub fn refresh(&mut self, source: &dyn ThreadSource) -> bool {
        let mut moved = false;
        let (catalog, catalog_error) = read(source);
        if !(Arc::ptr_eq(&catalog, &self.catalog) && catalog_error == self.catalog_error) {
            self.catalog = catalog;
            self.catalog_error = catalog_error;
            self.limits = source.limits();
            let offered = |selection: &Selection| {
                self.catalog
                    .provider(&selection.instance)
                    .is_some_and(|provider| {
                        provider
                            .offerable_models(Some(&selection.model))
                            .any(|model| model.slug == selection.model)
                    })
            };
            if !offered(&self.selection) {
                self.selection = first_choice(source, &self.catalog);
            } else {
                self.selection = self.catalog.rebase(
                    Some(&self.selection),
                    &self.selection.instance,
                    &self.selection.model,
                );
            }
            self.slash = slash::Slash::new(inventory(source, &self.selection));
            moved = true;
        }
        self.follow(source) || moved
    }

    /// Points the composer at an open thread — its own mode, model, effort and
    /// permissions — or back at the draft's defaults for a new one.
    pub fn follow_thread(&mut self, source: &dyn ThreadSource, id: Option<ThreadId>) {
        if id.is_none() {
            // A draft again: what a new thread starts on.
            self.selection = first_choice(source, &self.catalog);
            self.mode = 0;
            self.permission = 1;
        }
        self.follows = id.map(|thread| Followed {
            thread,
            // Nothing is known yet, so the next read of the thread fills
            // all three in.
            interaction: String::new(),
            runtime: String::new(),
            selection: Selection {
                instance: String::new(),
                model: String::new(),
                options: vec![],
            },
        });
        self.follow(source);
    }

    /// Sends the open thread's composer choices to its source when the
    /// person changed them here: a mode or permission picked, a model or an
    /// effort chosen. They stood in the chips but never reached the server,
    /// so the thread ran on as before (the TUI sends them at once). A value
    /// not yet read from the thread is never sent over it, and a model
    /// picker serving a Settings row writes there instead. Says whether it
    /// sent anything.
    pub fn push(&mut self, source: &mut dyn ThreadSource) -> bool {
        if self.target.is_some() || self.stash.is_some() {
            return false;
        }
        let runtime = self.permission_id();
        let interaction = self.mode_id();
        let selection = self.selection.clone();
        let Some(follows) = &mut self.follows else {
            return false;
        };
        let mut sent = false;
        let known = !follows.runtime.is_empty() && !follows.interaction.is_empty();
        // Review is a one-off per-turn mode, never persisted on the thread via
        // `thread.interaction-mode.set` (which only accepts sticky modes).
        let sticky_interaction = if interaction == "review" {
            follows.interaction.as_str()
        } else {
            interaction
        };
        if known && (follows.runtime != runtime || follows.interaction != sticky_interaction) {
            source.set_modes(follows.thread, runtime, sticky_interaction);
            follows.runtime = runtime.to_string();
            follows.interaction = sticky_interaction.to_string();
            sent = true;
        }
        if !follows.selection.model.is_empty()
            && !selection.model.is_empty()
            && follows.selection != selection
        {
            source.set_model(follows.thread, selection.clone());
            follows.selection = selection;
            sent = true;
        }
        sent
    }

    /// Restores the mode chip to the open thread's sticky mode after a one-off
    /// turn mode (such as `review`) is sent.
    pub fn reset_one_off_mode(&mut self) {
        let Some(follows) = &self.follows else {
            return;
        };
        if let Some(at) = INTERACTION_MODES
            .iter()
            .position(|(id, _)| *id == follows.interaction)
        {
            self.mode = at;
        }
    }

    /// Takes the open thread's values again, when the source reports them
    /// moved: a thread started from a draft keeps the values it was started
    /// with, and a model or a mode changed elsewhere shows here without the
    /// thread being reopened. Says whether it changed the composer.
    fn follow(&mut self, source: &dyn ThreadSource) -> bool {
        let Some(follows) = &mut self.follows else {
            return false;
        };
        let threads = source.list_threads();
        let Some(thread) = threads.get(follows.thread) else {
            // The thread is gone: the composer is a draft's again.
            self.follows = None;
            return true;
        };
        let mut moved = false;
        if thread.interaction_mode != follows.interaction {
            if let Some(at) = INTERACTION_MODES
                .iter()
                .position(|(id, _)| *id == thread.interaction_mode)
            {
                self.mode = at;
            }
            follows.interaction = thread.interaction_mode.clone();
            moved = true;
        }
        if thread.runtime_mode != follows.runtime {
            if let Some(at) = words::RUNTIME_MODES
                .iter()
                .position(|id| *id == thread.runtime_mode)
            {
                self.permission = at;
            }
            follows.runtime = thread.runtime_mode.clone();
            moved = true;
        }
        if let Some(selection) = source.selection(follows.thread)
            && selection != follows.selection
        {
            self.selection = selection.clone();
            follows.selection = selection;
            moved = true;
        }
        moved
    }
}

/// The catalog and what went wrong reading it, as the source holds them now.
fn read(source: &dyn ThreadSource) -> (Arc<Catalog>, Option<String>) {
    match source.catalog() {
        CatalogState::Ready(catalog) => (catalog, None),
        CatalogState::Failed(why) => (Arc::new(Catalog::default()), Some(why)),
        CatalogState::Loading => (Arc::new(Catalog::default()), None),
    }
}

/// The model a new draft starts on: the one the project's newest thread runs
/// on, else the first an offerable provider lists.
fn first_choice(source: &dyn ThreadSource, catalog: &Catalog) -> Selection {
    source
        .project_selection("")
        .or_else(|| {
            catalog
                .offerable()
                .find_map(|provider| provider.models.first())
                .map(|model| Selection {
                    instance: catalog
                        .providers
                        .iter()
                        .find(|provider| provider.models.iter().any(|m| m.slug == model.slug))
                        .map_or_else(String::new, |provider| provider.instance.clone()),
                    model: model.slug.clone(),
                    options: vec![],
                })
        })
        .unwrap_or(Selection {
            instance: String::new(),
            model: String::new(),
            options: vec![],
        })
}

/// What the composer's `/` and `$` menus offer for that model.
fn inventory(
    source: &dyn ThreadSource,
    selection: &Selection,
) -> Option<Arc<Result<Inventory, String>>> {
    source.skills(
        &moxen_agent_data::composer_menu::Destination::Project(String::new()),
        Some(selection),
    )
}

impl Pickers {
    pub fn open(&mut self, kind: Kind) {
        // Effort lives directly inside the Model picker footer, so there is
        // one unified Model + Effort picker rather than two separate ones.
        let kind = if kind == Kind::Effort {
            Kind::Model
        } else {
            kind
        };
        if kind == Kind::Model {
            self.model_provider = None;
        }
        self.cursor = match kind {
            Kind::Model => self.model_index(),
            Kind::Effort => 0,
            Kind::Mode => self.mode,
            Kind::Permission => self.permission,
        };
        self.open = Some(kind);
        self.query = TextEdit::default();
    }

    pub fn close(&mut self) {
        self.open = None;
        if let Some(selection) = self.stash.take() {
            self.selection = selection;
        }
        self.target = None;
    }

    /// Opens the model picker for a settings row: it shows and edits
    /// `selection` (the row's provider, model and effort), and gives the
    /// composer its own back when it closes.
    pub fn open_for_setting(&mut self, target: SettingTarget, selection: Selection) {
        self.close();
        self.stash = Some(std::mem::replace(&mut self.selection, selection));
        self.target = Some(target);
        self.open(Kind::Model);
    }

    /// The catalog's providers the open picker offers.
    fn offered(&self) -> Vec<&Provider> {
        let kinds = self.target.as_ref().map(|target| &target.kinds);
        self.catalog
            .offerable()
            .filter(|provider| {
                kinds.is_none_or(|kinds| kinds.is_empty() || kinds.contains(&provider.driver))
            })
            .collect()
    }

    /// Puts a draft in the field with the caret at its end, for the snapshot
    /// of the `/` and `$` menus.
    pub fn draft(&mut self, text: &str) {
        self.edit.text = text.to_string();
        self.edit.focus = text.len();
        self.edit.anchor = self.edit.focus;
    }

    pub fn model_name(&self) -> String {
        self.catalog.model_name(&self.selection)
    }

    /// The name the catalog gives one model, for a row outside the composer
    /// (the research plan card's model dropdowns).
    pub fn model_label(&self, instance: &str, model: &str) -> String {
        self.catalog.model_name(&Selection {
            instance: instance.to_string(),
            model: model.to_string(),
            options: vec![],
        })
    }

    pub fn effort_label(&self) -> Option<String> {
        self.catalog.effort_label(&self.selection)
    }

    /// A bare model slug as a reply's header names it: the catalog's name
    /// ("Claude Sonnet 5.5") and the provider that serves it, for its mark
    /// and colour. The provider is `None` while the catalog does not know
    /// the slug.
    pub fn model_of_slug(&self, slug: &str) -> (String, Option<&Provider>) {
        let provider = self
            .catalog
            .providers
            .iter()
            .find(|provider| provider.models.iter().any(|model| model.slug == slug));
        (self.catalog.display_name(slug), provider)
    }

    pub fn mode_id(&self) -> &'static str {
        INTERACTION_MODES[self.mode.min(INTERACTION_MODES.len() - 1)].0
    }

    pub fn permission_id(&self) -> &'static str {
        words::RUNTIME_MODES[self.permission.min(words::RUNTIME_MODES.len() - 1)]
    }

    pub fn provider(&self) -> Option<&Provider> {
        self.catalog.provider(&self.selection.instance)
    }

    /// The plan usage the account reports for a provider instance: its own
    /// windows first, then its driver's, then what the catalog last said.
    fn provider_usage(&self, instance: &str) -> Option<(String, &'static str)> {
        let limits = usage::provider_limits(self.limits.as_deref(), Some(&self.catalog), instance);
        usage::compact_usage_summary(limits, now())
    }

    fn usage(&self) -> Option<(String, &'static str)> {
        self.provider_usage(&self.selection.instance)
    }

    pub fn choose_model(&mut self, instance: &str, model: &str) {
        self.selection = self.catalog.rebase(Some(&self.selection), instance, model);
        self.open = None;
        self.query = TextEdit::default();
    }

    pub fn choose_effort(&mut self, knob: &str, value: &str) {
        self.selection = self.selection.with_option(knob, value);
        self.open = None;
    }

    /// Updates the reasoning effort inline without dismissing the open model picker.
    pub fn set_effort(&mut self, knob: &str, value: &str) {
        self.selection = self.selection.with_option(knob, value);
    }

    pub fn choose_mode(&mut self, index: usize) {
        self.mode = index;
        self.open = None;
    }

    pub fn choose_permission(&mut self, index: usize) {
        self.permission = index;
        self.open = None;
    }

    /// Where the chosen model sits in the list the picker shows.
    fn model_index(&self) -> usize {
        let mut at = 0;
        for provider in self.catalog.offerable() {
            for model in provider.offerable_models(Some(&self.selection.model)) {
                if provider.instance == self.selection.instance
                    && model.slug == self.selection.model
                {
                    return at;
                }
                at += 1;
            }
        }
        0
    }

    /// The reasoning levels the chosen model takes, with their ids.
    fn effort_choices(&self) -> Vec<(String, String)> {
        let Some(model) = self.catalog.model(&self.selection) else {
            return vec![];
        };
        model
            .knobs
            .iter()
            .filter(|knob| catalog::is_effort(&knob.id))
            .flat_map(|knob| {
                knob.choices
                    .iter()
                    .map(|choice| (choice.id.clone(), choice.label.clone()))
            })
            .collect()
    }

    fn current_effort(&self) -> Option<String> {
        let model = self.catalog.model(&self.selection)?;
        model
            .knobs
            .iter()
            .find(|knob| catalog::is_effort(&knob.id))
            .and_then(|knob| catalog::knob_value(knob, &self.selection))
    }

    /// Whatever floats over the composer: an open picker, else the `/` or `$`
    /// menu for the word under the caret.
    pub fn overlay(&self, theme: Theme, width: f32) -> Option<El> {
        match self.open {
            Some(_) => self.menu(theme),
            None => self.slash.menu(&self.edit, theme, width),
        }
    }

    /// The picker, when one is open.
    pub fn menu(&self, theme: Theme) -> Option<El> {
        match self.open? {
            Kind::Model => Some(self.model_menu(theme)),
            Kind::Effort => Some(self.effort_menu(theme)),
            Kind::Mode => Some(self.mode_menu(theme)),
            Kind::Permission => Some(self.permission_menu(theme)),
        }
    }

    fn model_menu(&self, theme: Theme) -> El {
        let t = theme.palette();
        let query = self.query.text.trim().to_lowercase();
        // The prototype's picker reads the providers alphabetically, which
        // also keeps the group a window clamps short of from being the one
        // that carries a sign-in hint.
        let mut providers: Vec<&Provider> = self.offered();
        providers.sort_by_key(|provider| provider.name.to_lowercase());
        let show_rail = providers.len() > 1;
        let selected_provider = self
            .model_provider
            .as_deref()
            .filter(|id| providers.iter().any(|p| p.instance == *id));

        let mut menu = Menu::new("model-picker", words::model_title())
            .width(if show_rail { 600. } else { 384. })
            .fixed_height(376.);
        // From a settings row it hangs below the row's control; from the
        // composer, above its chip.
        menu = match &self.target {
            Some(target) => menu.anchor(target.anchor.clone(), Side::Bottom, Align::End, 6.),
            None => menu.anchor(MODEL_CHIP, Side::Top, Align::Start, 8.),
        };
        let mut menu = menu
            .search(
                &self.query,
                |state: &mut State| &mut state.pickers.query,
                words::search_models(),
                |state: &mut State, _| state.pickers.cursor = 0,
            )
            .search_icon(&GRID)
            .cursor(
                self.cursor,
                Nav::new(
                    |state: &State| state.pickers.cursor,
                    |state: &mut State, at| state.pickers.cursor = at,
                ),
            )
            .escape(|state: &mut State, _| {
                if !state.pickers.query.text.is_empty() {
                    state.pickers.query = TextEdit::default();
                    state.pickers.cursor = 0;
                    return true;
                }
                if state.pickers.model_provider.is_some() {
                    state.pickers.model_provider = None;
                    state.pickers.cursor = 0;
                    return true;
                }
                false
            })
            .dismiss(|state: &mut State, _| state.pickers.close());

        // Compute per-provider matched model counts so the siderail shows live
        // totals even while searching.
        let mut total_matches = 0usize;
        let mut counts: Vec<(&Provider, Vec<&ModelInfo>)> = Vec::with_capacity(providers.len());
        for provider in &providers {
            let models: Vec<&ModelInfo> = provider
                .offerable_models(Some(&self.selection.model))
                .filter(|model| {
                    query.is_empty()
                        || model.name.to_lowercase().contains(&query)
                        || model.slug.to_lowercase().contains(&query)
                        || provider.name.to_lowercase().contains(&query)
                })
                .collect();
            total_matches += models.len();
            counts.push((provider, models));
        }

        if show_rail {
            let all_active = selected_provider.is_none();
            let all_label = words::own("All", "Todos");
            let mut rail_list = col().w_full().gap(2.).py(4.).px(4.);
            rail_list = rail_list.child(
                moxen_ui::controls::button(
                    row().w_full().h(28.).px(8.).gap(8.).items_center(),
                    "model-provider-all",
                    all_label,
                    t,
                )
                .radius(radius::MD)
                .fill(if all_active {
                    t.overlay_selected
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if all_active {
                    t.overlay_selected
                } else {
                    t.overlay_hover
                })
                .checked(all_active)
                .on_press(|state: &mut State| {
                    state.pickers.model_provider = None;
                    state.pickers.cursor = 0;
                })
                .child(icon(&GRID, 13.).color(if all_active { t.ink_1 } else { t.ink_3 }))
                .child(
                    text(all_label)
                        .font(if all_active {
                            type_::UI_MEDIUM
                        } else {
                            type_::UI
                        })
                        .color(if all_active { t.ink_1 } else { t.ink_2 })
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(
                    text(total_matches.to_string())
                        .font(type_::MICRO.features("'tnum' 1"))
                        .color(t.ink_3),
                ),
            );
            for (provider, models) in &counts {
                let active = selected_provider == Some(provider.instance.as_str());
                let instance = provider.instance.clone();
                let key = format!(
                    "model-provider-{}",
                    provider.instance.replace(['/', '.'], "-")
                );
                rail_list = rail_list.child(
                    moxen_ui::controls::button(
                        row().w_full().h(28.).px(8.).gap(8.).items_center(),
                        &key,
                        &provider.name,
                        t,
                    )
                    .radius(radius::MD)
                    .fill(if active {
                        t.overlay_selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        t.overlay_selected
                    } else {
                        t.overlay_hover
                    })
                    .checked(active)
                    .on_press(move |state: &mut State| {
                        state.pickers.model_provider = Some(instance.clone());
                        state.pickers.cursor = 0;
                    })
                    .child(look::provider_tile(&provider.driver, t, 15.))
                    .child(
                        text(provider.name.clone())
                            .font(if active { type_::UI_MEDIUM } else { type_::UI })
                            .color(if active { t.ink_1 } else { t.ink_2 })
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .child(
                        text(models.len().to_string())
                            .font(type_::MICRO.features("'tnum' 1"))
                            .color(if models.is_empty() {
                                t.ink_disabled
                            } else {
                                t.ink_3
                            }),
                    ),
                );
            }
            let rail = col()
                .key("model-picker-rail")
                .w(RAIL_W)
                .min_w(RAIL_W)
                .max_w(RAIL_W)
                .min_h(0.)
                .border_sides([0., 1., 0., 0.], t.line_1)
                .scroll(rune::ScrollSpec::default())
                .scroll_edge_fade(12.)
                .child(rail_list);
            menu = menu.siderail(rail);
        }

        let mut shown = 0;
        for (provider, models) in counts {
            if let Some(only) = selected_provider
                && provider.instance != only
            {
                continue;
            }
            if models.is_empty() {
                continue;
            }
            let header = provider_header(provider, t);
            menu = menu.note(header);
            for model in models {
                let current = self.selection.instance == provider.instance
                    && self.selection.model == model.slug;
                let instance = provider.instance.clone();
                let slug = model.slug.clone();
                let mut item = Item::new(
                    format!("{}-{}", provider.instance, model.slug),
                    model.name.clone(),
                )
                .lead(look::provider_tile(&provider.driver, t, 18.))
                .checked(current);
                // The right column is the window the model reads, not the
                // range of efforts it takes: the effort has its own control
                // at the foot of the list.
                if let Some(size) = context_size(model, &self.selection) {
                    item = item.meta(size);
                }
                // Only a provider that is not installed blocks its rows; one
                // that is merely signed out names itself in the header and
                // still lets the choice stand (the sign-in failure surfaces
                // when the thread starts).
                if !provider.installed {
                    item = item.disabled(provider.unavailable().unwrap_or_default());
                }
                item =
                    item.on_pick(move |state: &mut State, _| state.choose_model(&instance, &slug));
                menu = menu.item(item);
                shown += 1;
            }
        }
        if let Some(footer) = self.effort_footer(t, show_rail) {
            menu = menu.footer(footer);
        }
        if shown == 0 {
            let empty_title = if self.query.text.trim().is_empty() {
                words::no_models().to_string()
            } else {
                format!("{} “{}”", words::no_models(), self.query.text.trim())
            };
            menu = menu.empty(
                empty_title,
                words::own(
                    "Try a provider, a model family, or a shorter word.",
                    "Prueba con un proveedor, una familia de modelos o una palabra más corta.",
                ),
            );
        }
        menu.build(theme)
    }

    /// The reasoning-effort knob id of the selected model, if it supports one.
    fn effort_knob_id(&self) -> Option<String> {
        self.catalog
            .model(&self.selection)
            .and_then(|model| model.knobs.iter().find(|knob| catalog::is_effort(&knob.id)))
            .map(|knob| knob.id.clone())
    }

    /// Inline segmented effort pills for the model picker footer: clean 1-click
    /// selection aligned with the right model column so it never overhangs past
    /// the provider rail divider.
    fn effort_segmented_strip(
        &self,
        t: Palette,
        close_on_pick: bool,
        align_rail: bool,
    ) -> Option<El> {
        let levels = self.effort_choices();
        let knob = self.effort_knob_id()?;
        if levels.is_empty() {
            return None;
        }
        let current = self.current_effort();
        let title = words::effort_title();
        // A model with many efforts (GPT-6.3 Astra has seven, up to
        // Persistent) ran past the picker's edge. The segments keep their
        // room when they fit beside the title, share the width more tightly
        // when they do not, and move under the title when even that is too
        // wide; past that they wrap rather than overflow.
        let menu_w = if align_rail { 600. } else { 384. };
        let title_w = rune::text::advance(&title, type_::SMALL) + 8.;
        let beside = if align_rail {
            menu_w - 16. - (RAIL_W - 8.) - 8.
        } else {
            menu_w - 16. - title_w
        };
        let under = menu_w - 16.;
        let natural = |pad: f32| {
            levels
                .iter()
                .map(|(_, label)| rune::text::advance(label, type_::UI_MEDIUM) + 2. * pad + 2.)
                .sum::<f32>()
                + 2. * (levels.len() as f32 - 1.)
                + 6.
        };
        let (pad, stacked) = if natural(9.) <= beside {
            (9., false)
        } else if natural(5.) <= beside || align_rail {
            (5., false)
        } else {
            (5., true)
        };
        let room = if stacked { under } else { beside };
        let tight = pad < 9.;
        let mut pills = row()
            .items_center()
            .gap(2.)
            .padding(2.)
            .radius(radius::MD)
            .fill(t.overlay_hover)
            .border(1., t.line_1);
        if tight {
            pills = pills.w(room).max_w(room).flex_wrap();
        }
        for (id, label) in &levels {
            let active = current.as_deref() == Some(id.as_str());
            let value = id.clone();
            let knob = knob.clone();
            let key = format!(
                "{}-{}",
                if close_on_pick {
                    "effort-picker"
                } else {
                    "effort-inline"
                },
                id
            );
            let segment = row().h(24.).px(pad).items_center().justify_center();
            let segment = if tight { segment.grow(1.) } else { segment };
            let mut btn = moxen_ui::controls::button(segment, &key, label, t)
                .radius(radius::SM)
                .checked(active)
                .fill(if active {
                    t.surface_raised
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if active {
                    t.surface_raised
                } else {
                    t.overlay_pressed
                })
                .border(1., if active { t.line_2 } else { Color::TRANSPARENT })
                .child(
                    text(label.clone())
                        .font(if active {
                            type_::UI_MEDIUM
                        } else {
                            type_::SMALL
                        })
                        .color(if active { t.ink_1 } else { t.ink_2 })
                        .nowrap(),
                );
            btn = if close_on_pick {
                btn.on_press(move |state: &mut State| state.pickers.choose_effort(&knob, &value))
            } else {
                btn.on_press(move |state: &mut State| state.pick_effort(&knob, &value))
            };
            pills = pills.child(btn);
        }
        if stacked {
            return Some(
                col()
                    .key("effort-footer")
                    .w_full()
                    .gap(6.)
                    .child(text(&title).font(type_::SMALL).color(t.ink_3))
                    .child(pills),
            );
        }
        let mut bar = row().key("effort-footer").w_full().items_center().gap(8.);
        if align_rail {
            // The panel footer has 8pt left padding, so a slot 8pt short of
            // the rail lines the segmented control up flush with the model
            // list column (zero overhang past the rail divider).
            bar = bar
                .child(
                    row()
                        .w(RAIL_W - 8.)
                        .min_w(RAIL_W - 8.)
                        .items_center()
                        .child(text(&title).font(type_::SMALL).color(t.ink_3)),
                )
                .child(pills);
        } else {
            bar = bar
                .child(text(&title).font(type_::SMALL).color(t.ink_3))
                .child(el().grow(1.))
                .child(pills);
        }
        Some(bar)
    }

    /// Direct segmented effort selector at the foot of the model list (no
    /// secondary popover).
    fn effort_footer(&self, t: Palette, show_rail: bool) -> Option<El> {
        self.effort_segmented_strip(t, false, show_rail)
    }

    fn effort_menu(&self, theme: Theme) -> El {
        self.model_menu(theme)
    }

    fn mode_menu(&self, theme: Theme) -> El {
        let t = theme.palette();
        let mut menu = Menu::new("mode-picker", words::mode_title())
            .width(344.)
            .title(words::mode_title())
            .anchor(MODE_CHIP, Side::Top, Align::Start, 8.)
            .cursor(
                self.cursor,
                Nav::new(
                    |state: &State| state.pickers.cursor,
                    |state: &mut State, at| state.pickers.cursor = at,
                ),
            )
            .dismiss(|state: &mut State, _| state.pickers.close());
        for (index, (id, label)) in INTERACTION_MODES.iter().enumerate() {
            let at = index;
            let ink = look::mode_ink(id, t);
            let badge = row()
                .size(26., 26.)
                .center()
                .radius(radius::SM)
                .fill(ink.alpha(0.14))
                .child(icon(mode_glyph(id), 14.).color(ink));
            menu = menu.item(
                Item::new(*id, words::tr(label))
                    .lead(badge)
                    .description(words::mode_description(id))
                    .checked(self.mode == index)
                    .on_pick(move |state: &mut State, _| {
                        // Research carries a depth toggle in the footer, so
                        // picking it keeps the menu open to adjust depth.
                        if INTERACTION_MODES[at].0 == "research" {
                            state.pickers.mode = at;
                            state.pickers.cursor = 0;
                        } else {
                            state.pickers.choose_mode(at);
                        }
                    }),
            );
        }
        if self.mode_id() == "research" {
            let mut seg = row()
                .items_center()
                .gap(2.)
                .padding(2.)
                .radius(radius::MD)
                .fill(t.overlay_hover)
                .border(1., t.line_1);
            for (scope, key) in [
                (Scope::Single, "mode-picker-research-single"),
                (Scope::Multiple, "mode-picker-research-multiple"),
            ] {
                let active = self.research_scope == scope;
                seg = seg.child(
                    moxen_ui::controls::button(
                        row().h(24.).px(9.).gap(5.).items_center(),
                        key,
                        scope.label(),
                        t,
                    )
                    .radius(radius::SM)
                    .checked(active)
                    .fill(if active {
                        t.surface_raised
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        t.surface_raised
                    } else {
                        t.overlay_pressed
                    })
                    .border(1., if active { t.line_2 } else { Color::TRANSPARENT })
                    .child(
                        text(scope.label())
                            .font(if active {
                                type_::UI_MEDIUM
                            } else {
                                type_::SMALL
                            })
                            .color(if active { t.ink_1 } else { t.ink_2 })
                            .nowrap(),
                    )
                    .child(
                        text(scope.note())
                            .font(type_::MICRO)
                            .color(t.ink_3)
                            .nowrap(),
                    )
                    .on_press(move |state: &mut State| {
                        state.pickers.research_scope = scope;
                        state.pickers.close();
                    }),
                );
            }
            menu = menu.footer(
                row()
                    .w_full()
                    .items_center()
                    .gap(8.)
                    .child(
                        text(words::own("Depth", "Alcance"))
                            .font(type_::SMALL)
                            .color(t.ink_3),
                    )
                    .child(el().grow(1.))
                    .child(seg),
            );
        }
        menu.build(theme)
    }

    fn permission_menu(&self, theme: Theme) -> El {
        let mut menu = Menu::new("permission-picker", words::permission_title())
            .width(352.)
            .title(words::permission_question())
            .anchor(PERMISSION_CHIP, Side::Top, Align::End, 8.)
            .cursor(
                self.cursor,
                Nav::new(
                    |state: &State| state.pickers.cursor,
                    |state: &mut State, at| state.pickers.cursor = at,
                ),
            )
            .dismiss(|state: &mut State, _| state.pickers.close());
        for (index, id) in words::RUNTIME_MODES.iter().enumerate() {
            let at = index;
            let mut item = Item::new(*id, words::runtime_name(id))
                .glyph(permission_glyph(id))
                .description(words::runtime_description(id))
                .checked(self.permission == index)
                .on_pick(move |state: &mut State, _| state.pickers.choose_permission(at));
            if *id == "full-access" {
                item = item.tone(Tone::Warn);
                if self.approval_pending {
                    item = item.disabled(words::answer_first());
                }
            }
            menu = menu.item(item);
        }
        menu.build(theme)
    }

    /// One of the bar's quiet actions, as the prototype's `.bar-icon`: a
    /// 30 pt square with no fill at rest, the overlay and full ink on hover.
    pub(crate) fn bar_icon(
        key: &str,
        label: &str,
        glyph: &'static rune::Icon,
        t: Palette,
        active: bool,
    ) -> El {
        moxen_ui::controls::button(row().size(30., 30.).center(), key, label, t)
            .help(label)
            .disabled(!active)
            .child(if active {
                icon(glyph, 15.).color(t.ink_2).group_color(t.ink_1)
            } else {
                icon(glyph, 15.).color(t.ink_disabled)
            })
            .hover_group()
    }

    /// The composer: its chips, its field and its bar.
    pub fn composer(&self, theme: Theme) -> El {
        self.composer_with(theme, false, false, false, None)
    }

    /// The same composer inside an open thread: while a turn runs the field
    /// steers it and Stop stands beside Send, which queues the message.
    /// `attachments` rides above the bar, when the draft has any.
    pub fn thread_composer(&self, theme: Theme, running: bool, attachments: Option<El>) -> El {
        self.composer_with(theme, running, true, false, attachments)
    }

    /// The same composer in a place that is not the window — a research run's
    /// pane, the docked lead — where the header's chips do not all fit: the
    /// narrow header keeps the mode, the model and the effort, and the
    /// permission chip waits for the thread screen (`LOCAL-075`).
    pub fn narrow_thread_composer(
        &self,
        theme: Theme,
        running: bool,
        attachments: Option<El>,
    ) -> El {
        self.composer_with(theme, running, true, true, attachments)
    }

    /// `compact` leaves the plan usage out of the bar, for a thread whose own
    /// status line carries it; `narrow` leaves the permission chip out of the
    /// header, for a composer narrower than the window's.
    fn composer_with(
        &self,
        theme: Theme,
        running: bool,
        compact: bool,
        narrow: bool,
        attachments: Option<El>,
    ) -> El {
        let t = theme.palette();
        let placeholder = if running {
            crate::thread::words::steer()
        } else {
            words::ask_follow_up()
        };
        let field = crate::attachments_ui::decorate_input(
            text_input(&self.edit, type_::BODY)
                .key("message")
                .w_full()
                .label(placeholder)
                .placeholder(placeholder, t.ink_3)
                .caret(t.ink_1, t.accent_soft)
                .on_edit(|state: &mut State| &mut state.pickers.edit)
                .on_input_paste(|state: &mut State, content, _| state.paste_into_draft(content))
                .on_input_key(
                    move |state: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
                        let waiting_limit = state.thread.origin == crate::thread::Origin::Source
                            && state
                                .source
                                .server()
                                .usage_limit(state.thread.source_id)
                                .is_some_and(|u| u.continue_at_ms.is_some());
                        if (running || waiting_limit)
                            && ev.key == rune::Key::Tab
                            && !ev.mods.shift
                            && !ev.mods.primary()
                            && !ev.mods.alt
                            && (!state.pickers.edit.text.trim().is_empty()
                                || !state.attachments.is_empty())
                        {
                            state.queue_to_thread(tx);
                            return true;
                        }
                        false
                    },
                )
                .on_submit(|state: &mut State, tx| state.send_to_thread(tx)),
            theme,
        );
        let can_send = !self.edit.text.trim().is_empty() || attachments.is_some();
        let send =
            moxen_ui::controls::button(row().size(30., 30.).center(), "send", words::send(), t)
                .radius(radius::FULL)
                .fill(if can_send {
                    t.surface_inverse
                } else {
                    t.overlay_selected
                })
                .hover_fill(t.surface_inverse)
                .press_fill(t.surface_inverse)
                .disabled(!can_send)
                .child(icon(&icons::SEND, 16.).color(if can_send {
                    t.ink_inverse
                } else {
                    t.ink_disabled
                }))
                .on_press_tx(State::send_to_thread);
        let bar = row()
            .w_full()
            .items_center()
            .gap(2.)
            .pl(6.)
            .pr(8.)
            .pb(8.)
            .pt(4.)
            .child(
                Self::bar_icon("attach", words::attach(), &icons::ATTACH, t, true)
                    .on_press_tx(State::attach_files),
            )
            .child(el().w(6.));
        let bar = if compact {
            bar
        } else {
            bar.child(self.usage_text(t))
        };
        let bar = bar
            .child(el().grow(1.))
            // Neither of these is connected: a press says so where it is
            // drawn, and the tooltip names the action it would be.
            .child(
                Self::bar_icon("improve", words::improve(), &icons::SPARK, t, false)
                    .help(words::improve_note()),
            )
            .child(
                Self::bar_icon(
                    "copy",
                    words::copy_draft(),
                    &icons::COPY,
                    t,
                    !self.edit.text.is_empty(),
                )
                .on_press_tx(|state: &mut State, tx| tx.copy(state.pickers.edit.text.clone())),
            )
            .child(
                Self::bar_icon(
                    "external",
                    words::external_editor(),
                    &icons::EXTERNAL,
                    t,
                    false,
                )
                .help(words::external_editor_note()),
            )
            .child(el().size(1., 14.).mx(4.).fill(t.line_2));
        // One round button, two jobs: while a turn runs with nothing typed
        // it stops the agent; once there is a message it sends it (steering
        // the turn), and a quiet Stop waits beside it.
        let stop = |primary: bool| {
            let button = moxen_ui::controls::button(
                row().size(30., 30.).center(),
                "stop",
                crate::thread::words::stop(),
                t,
            )
            .radius(radius::FULL)
            .help(crate::thread::words::stop())
            .on_press(|state: &mut State| state.stop_thread());
            if primary {
                button
                    .fill(t.surface_inverse)
                    .hover_fill(t.surface_inverse)
                    .press_fill(t.surface_inverse)
                    .child(icon(&crate::glyphs::STOP, 12.).color(t.ink_inverse))
            } else {
                button
                    .fill(Color::TRANSPARENT)
                    .border(1., t.line_2)
                    .child(icon(&crate::glyphs::STOP, 11.).color(t.ink_2))
            }
        };
        let bar = if running && can_send {
            bar.child(stop(false)).child(el().w(4.)).child(send.help(
                moxen_agent_data::language::desktop(
                    "Steer (Enter) · Queue (Tab)",
                    "Desviar (Enter) · Encolar (Tab)",
                ),
            ))
        } else if running {
            bar.child(stop(true))
        } else {
            bar.child(send)
        };
        // The field's text starts where the chips' labels do, 14 pt in;
        // attachments sit directly above the prompt so image previews are
        // visible without competing with the bottom bar.
        let mut inner = col()
            .key("composer")
            .w_full()
            .radius(radius::XL)
            .fill(t.surface_raised)
            .child(self.header(theme, narrow));
        if let Some(attachments) = attachments {
            inner = inner.child(col().px(14.).pt(10.).pb(2.).child(attachments));
        }
        inner = inner.child(
            col()
                .px(14.)
                .pt(10.)
                .pb(4.)
                .min_h(46.)
                .child(auto_grow(field, 1, 8)),
        );
        moxen_ui::tokens::Elevation::Raised
            .apply(inner, theme)
            .child(bar)
            .on_drop_files(|state: &mut State, paths, _| state.attach(paths.iter().cloned()))
    }

    fn header(&self, theme: Theme, narrow: bool) -> El {
        let t = theme.palette();
        let mut head = row()
            .w_full()
            .items_center()
            .gap(4.)
            .px(6.)
            .pt(6.)
            .child(self.mode_chip(t))
            .child(self.model_chip(t))
            .child(el().grow(1.));
        if !narrow {
            head = head.child(self.permission_chip(t));
        }
        head
    }

    fn mode_chip(&self, t: Palette) -> El {
        let id = self.mode_id();
        let ink = look::mode_ink(id, t);
        let said = words::mode(id);
        moxen_ui::controls::button(
            row().h(28.).px(8.).items_center().gap(6.),
            MODE_CHIP,
            &format!("{} · {said}", words::mode_title()),
            t,
        )
        .fill(if self.open == Some(Kind::Mode) {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.overlay_hover)
        .expanded(self.open == Some(Kind::Mode))
        .child(
            text(if id == "research" {
                format!("{said} · {}", self.research_scope.label())
            } else {
                said
            })
            .font(type_::UI_MEDIUM)
            .color(ink),
        )
        .child(icon(&icons::DOWN, 12.).color(t.ink_3))
        .on_press(|state: &mut State| state.pickers.open(Kind::Mode))
    }

    /// One unified Model + Effort chip (matching the desktop mockup): clicking
    /// opens the model picker with inline segmented effort controls at its foot.
    fn model_chip(&self, t: Palette) -> El {
        let title = words::model_title();
        let model_ink = self.provider().map_or(t.ink_2, |provider| {
            look::provider_ink(&provider.driver, &provider.instance, t)
        });
        let effort = self.effort_label().unwrap_or_default();
        let aria = if effort.is_empty() {
            format!("{title} · {}", self.model_name())
        } else {
            format!("{title} · {} · {effort}", self.model_name())
        };
        let mut btn = moxen_ui::controls::button(
            row().h(28.).px(8.).items_center().gap(6.),
            MODEL_CHIP,
            &aria,
            t,
        )
        .fill(if self.open == Some(Kind::Model) {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.overlay_hover)
        .expanded(self.open == Some(Kind::Model))
        .child(self.provider().map_or_else(
            || el().size(14., 14.),
            |provider| look::provider_tile(&provider.driver, t, 14.),
        ))
        .child(
            text(self.model_name())
                .font(type_::UI_MEDIUM)
                .color(model_ink),
        );
        if !effort.is_empty() {
            btn = btn.child(text(effort).font(type_::UI).color(t.effort));
        }
        btn.child(icon(&icons::DOWN, 12.).color(t.ink_3))
            .on_press(|state: &mut State| state.pickers.open(Kind::Model))
    }

    fn permission_chip(&self, t: Palette) -> El {
        let id = self.permission_id();
        let said = words::runtime_name(id);
        let ink = if id == "full-access" {
            t.state_wait_ink
        } else {
            t.ink_2
        };
        moxen_ui::controls::button(
            row().h(28.).px(8.).items_center().gap(6.),
            PERMISSION_CHIP,
            &format!("{} · {said}", words::permission_title()),
            t,
        )
        .fill(if self.open == Some(Kind::Permission) {
            t.overlay_selected
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.overlay_hover)
        .expanded(self.open == Some(Kind::Permission))
        .child(icon(&icons::LOCK, 12.).color(ink))
        .child(
            text(words::runtime_name(id))
                .font(type_::UI_MEDIUM)
                .color(ink),
        )
        .child(icon(&icons::DOWN, 12.).color(t.ink_3))
        .on_press(|state: &mut State| state.pickers.open(Kind::Permission))
    }

    fn usage_text(&self, t: Palette) -> El {
        match self.usage() {
            Some((words, tone)) => text(words)
                .font(type_::SMALL.features("'tnum' 1"))
                .color(look::token(tone, t))
                .help(words::own(
                    "Plan usage, as the provider reports it",
                    "Uso del plan, según el proveedor",
                )),
            None => text(words::own("no usage yet", "sin uso todavía"))
                .font(type_::SMALL)
                .color(t.ink_3),
        }
    }

    /// The picker screen: the composer at the foot of an empty thread canvas,
    /// with its picker above it.
    pub fn screen(&self, theme: Theme, width: f32, height: f32) -> El {
        let t = theme.palette();
        let column = (width - 96.).clamp(320., 720.);
        // Under the composer: what the screen has to say, when it has
        // something to say, and the account's own usage reading.
        let mut note = row().w(column).px(8.).pt(6.).gap(8.).items_center();
        if let Some(said) = self.notice.clone().or_else(|| self.catalog_error.clone()) {
            note = note.child(text(said).font(type_::SMALL).color(t.ink_3));
        }
        let content = col()
            .w_full()
            .h_full()
            .items_center()
            .justify_end()
            .pb(28.)
            .child(col().w(column).child(self.composer(theme)))
            .child(note.child(el().grow(1.)).child(self.usage_text(t)));
        // The menu rides at the screen's root: an anchored overlay has to
        // escape its anchor's ancestors to draw above them.
        let mut screen = col()
            .key("picker-screen")
            .w_full()
            .h(height)
            .fill(t.surface_canvas)
            .child(content);
        if let Some(menu) = self.overlay(theme, column) {
            screen = screen.child(menu);
        }
        screen
    }
}

/// The family a provider's models are grouped under, as the prototype labels
/// the group: `Claude`, not the account's own `Claude Code`. The plan usage
/// stays out of the header: it is on the composer's bar, and a provider's
/// group is about its models.
fn group_label(provider: &Provider) -> String {
    // The same name the rail beside it gives the provider.
    provider.name.clone()
}

/// A provider's name over its models. A provider that cannot start a thread
/// says why where a usage reading would go, in the server's own words ("Run
/// codex login").
fn provider_header(provider: &Provider, t: Palette) -> El {
    let mut head = row()
        .w_full()
        .h(28.)
        .items_end()
        .px(8.)
        .pb(2.)
        .gap(6.)
        .child(
            text(group_label(provider))
                .font(type_::SMALL.lh(16.))
                .color(t.ink_3),
        )
        .child(el().grow(1.));
    if let Some(reason) = provider.unavailable() {
        head = head.child(
            text(reason)
                .font(type_::SMALL.lh(16.))
                .color(t.ink_2)
                .truncate(),
        );
    }
    head
}

/// The clock the usage rows read their resets from.
fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn context_size(model: &ModelInfo, selection: &Selection) -> Option<String> {
    let knob = model
        .knobs
        .iter()
        .find(|knob| knob.id.to_lowercase().contains("context"))?;
    let id = catalog::knob_value(knob, selection)?;
    knob.choices
        .iter()
        .find(|choice| choice.id == id)
        .map(|choice| choice.label.clone())
}

fn mode_glyph(id: &str) -> &'static rune::Icon {
    match id {
        "research" => &glyphs::RESEARCH,
        "orchestrate" => &glyphs::ORCHESTRATE,
        "review" => &glyphs::REVIEW,
        _ => &glyphs::BUILD,
    }
}

fn permission_glyph(id: &str) -> &'static rune::Icon {
    match id {
        "auto-accept-edits" => &glyphs::AUTO_EDITS,
        "auto" => &glyphs::AUTO,
        "full-access" => &glyphs::FULL_ACCESS,
        _ => &glyphs::SUPERVISE,
    }
}
