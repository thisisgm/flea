//! The Settings panel's state: the section, the side that holds the keyboard, the cursor row and the search query.
use super::geometry::{self, Scale, CARD_W};
use super::seams::{Facts, Request, Store};
use flea::i18n::I18n;
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::{
    about,
    edit::{self, Edit},
    pages::{self, State, SECTIONS},
    rows::{first_row, focusable, Kind, Row},
    search::{self, Group},
    Text,
};
use std::sync::Arc;

mod icons;
mod navigation;
mod scroll;
mod search_keys;
mod store;
pub mod tag_names;

/// What a pointer pressed on a pane row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Row,
    Step,
    Pick(usize),
    Remove,
    ResetTag(usize),
    /// A favourite's or a column's grip released this many rows from where it was pressed.
    Drag(isize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Rail,
    Pane,
}

pub struct Panel {
    pub section: &'static str,
    pub side: Side,
    pub cursor: usize,
    /// The pane's scroll, moved only as far as the cursor row needs.
    pub scroll: f32,
    /// Set when a cursor relocates while the rail holds focus; consumed when focus returns to the pane.
    pending_reveal: bool,
    /// None while the search field is closed; Some with the typed text while it is open.
    pub query: Option<String>,
    /// Active inline tag-name edit in Settings > Places, if any.
    pub tag_edit: Option<tag_names::TagEdit>,
    /// Refusal notice left on a tag row after focus leaves a conflicting draft.
    pub tag_notice: Option<(usize, String)>,
    /// The highlighted result while a query stands, counted across every group's hits.
    pub hit: usize,
    /// The results' scroll while a query stands, and their drawn height that holds it.
    pub results_scroll: f32,
    pub results_height: f32,
    results_layout: scroll::ResultsLayout,
    /// A key moved the highlight, so the next frame brings that result into view.
    pub hit_moved: bool,
    pub rows: Vec<Row>,
    pub results: Vec<Group>,
    pub save_error: Option<Text>,
    pub make_default: Vec<Row>,
    /// The user's key file and the plugin actions it may bind, for the Keys pane's Your Keys group.
    pub user_keys: Option<pages::UserKeyFacts>,
    pub requests: Vec<Request>,
    pub catalog: Arc<I18n>,
    pub facts: Facts,
    /// The pane's inside as last laid out, each row's line count, and each group heading's layout kind.
    pub pane: (f32, f32),
    pub lines: Vec<usize>,
    pub group_layouts: Vec<geometry::GroupLayoutKind>,
    /// The text size every row and the card measure at.
    pub scale: Scale,
    /// View's height, which sets the card's, so the card keeps one height whichever section is open.
    pub view_height: f32,
    /// A favourite's or a column's grip held down: its row and how far below that row's middle it was pressed.
    pub grip: Option<(usize, f32)>,
    pub(in crate::g2::settings_pages) generation: u64,
    store: Box<dyn Store>,
    pub(crate) icon_packs: Option<Arc<[(String, String)]>>,
    pub(crate) icon_packs_requested: bool,
    everything: Vec<(usize, Vec<Row>)>,
}

impl Panel {
    pub fn new(store: Box<dyn Store>, facts: Facts, catalog: Arc<I18n>) -> Self {
        let mut panel = Self {
            section: SECTIONS[0].id,
            side: Side::Pane,
            cursor: 0,
            scroll: 0.,
            pending_reveal: false,
            query: None,
            tag_edit: None,
            tag_notice: None,
            hit: 0,
            results_scroll: 0.,
            results_height: 0.,
            results_layout: scroll::ResultsLayout::default(),
            hit_moved: false,
            rows: Vec::new(),
            results: Vec::new(),
            save_error: None,
            make_default: Vec::new(),
            user_keys: None,
            requests: Vec::new(),
            catalog,
            facts,
            pane: geometry::pane_size(CARD_W, geometry::BOARD_CARD_H, Scale::default()),
            lines: Vec::new(),
            group_layouts: Vec::new(),
            scale: Scale::default(),
            view_height: 0.,
            grip: None,
            generation: 0,
            store,
            icon_packs: None,
            icon_packs_requested: false,
            everything: Vec::new(),
        };
        panel.rebuild();
        panel.cursor = first_row(&panel.rows);
        panel
    }

    pub fn document(&self) -> &Json {
        self.store.document()
    }

    fn preset(&self) -> &str {
        pages::at(self.store.document(), &["keys"])
            .and_then(Json::as_str)
            .unwrap_or("default")
    }

    pub(super) fn section_rows(&self, section: &str) -> Vec<Row> {
        if section == "language" {
            return about::language_rows(&self.catalog);
        }
        let data = self.store.document();
        let state = State {
            home: &self.facts.home,
            preset: self.preset(),
            base_size: self.facts.base_size,
            monitor_scale: self.facts.monitor_scale,
            hyprland_session: self.facts.hyprland_session,
            hypr_animations: self.facts.hypr_animations,
            save_error: self.save_error.clone(),
            favourite_statuses: &self.facts.favourite_statuses,
            user_keys: self.user_keys.as_ref(),
            ..State::new(data)
        };
        let checks = pages::at(data, &["updates", "autoCheck"]).and_then(Json::as_bool);
        // Plugins rows are the plugin unit's, handed in through its own seam; none are registered yet.
        let mut rows = pages::rows(section, &state, Vec::new(), || {
            let mut rows = about::rows(
                &self.facts.about,
                about::auto_check(checks),
                &self.facts.language,
                self.make_default.clone(),
            );
            if let Some(language) = about::language_row(&self.catalog)
                && let Some(row) = rows.iter_mut().find(|row| row.id == "language")
            {
                *row = language;
            }
            rows
        });
        if section == "display" {
            rows.extend(icons::rows(data, self.icon_packs.as_deref().unwrap_or(&[])));
        }
        rows
    }

    pub(super) fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Rows come from the document, so every write or catalog change rebuilds the pane and any standing search.
    pub fn rebuild(&mut self) {
        self.bump_generation();
        let rows = self.section_rows(self.section);
        let old = std::mem::replace(&mut self.rows, rows);
        self.view_height = geometry::heights(&self.section_rows("view"), &[], self.scale)
            .iter()
            .sum();
        self.follow(&old);
        if self.query.is_some() {
            self.everything = SECTIONS
                .iter()
                .enumerate()
                .map(|(index, section)| match section.id {
                    // The plugin pane draws Plugins itself; search reads the rows it handed over.
                    "plugins" => (index, self.facts.plugin_rows.clone()),
                    id => (index, self.section_rows(id)),
                })
                .collect();
            self.results = search::search(
                &self.everything,
                self.query.as_deref().unwrap_or(""),
                &self.catalog,
            );
            self.hit = self.hit.min(self.hit_count().saturating_sub(1));
        }
    }

    pub fn set_catalog(&mut self, catalog: Arc<I18n>) {
        let selected = self.search_selection();
        self.catalog = catalog;
        self.rebuild();
        self.restore_search_selection(selected);
    }

    /// The title names the pane; while a query stands no section is current, so it reads Settings.
    pub fn title(&self) -> String {
        if self.query.as_deref().is_some_and(|query| !query.is_empty()) {
            return self.catalog.tr("settings.title");
        }
        self.catalog
            .tr(SECTIONS[pages::section_index(self.section)].label)
    }

    pub fn show_section(&mut self, id: &'static str) {
        // A grip still held from another section or showing never lands on this one's rows.
        self.grip = None;
        self.pending_reveal = false;
        self.leave_tag_edit();
        self.section = id;
        self.rebuild();
        self.cursor = first_row(&self.rows);
        self.scroll = 0.;
        self.reveal();
    }

    /// A new text size re-measures View, which sets the card's height, and keeps the cursor row in view.
    pub fn set_scale(&mut self, scale: Scale) {
        if scale != self.scale {
            self.scale = scale;
            self.rebuild();
            self.reveal();
        }
    }

    /// The window's own layout: a pane of another size or a hint that wraps otherwise moves the scroll.
    pub fn laid_out(&mut self, pane: (f32, f32), lines: Vec<usize>) {
        self.laid_out_with_groups(pane, lines, Vec::new());
    }

    pub(crate) fn reveal(&mut self) {
        self.pending_reveal = false;
        self.scroll = geometry::reveal_with_groups(
            &self.rows,
            &self.heights(),
            &self.group_layouts,
            self.cursor,
            self.scroll,
            self.pane.1,
            self.scale,
        );
    }

    /// Takes pane focus for an explicit pointer target, clearing any stale rail-relocation reveal.
    pub(in crate::g2::settings_pages) fn focus_pane_row(&mut self, index: usize) {
        self.pending_reveal = false;
        self.side = Side::Pane;
        self.cursor = index;
    }

    /// A press on a row, a chevron, a segment cell or a ruler tick, each the writer its key reaches.
    pub fn press(&mut self, index: usize, target: Press) {
        if !self.rows.get(index).is_some_and(focusable) {
            return;
        }
        self.commit_other_tag_edit(index);
        self.focus_pane_row(index);
        match target {
            Press::Row => self.activate(index),
            Press::Step => self.step(index, 1),
            Press::Pick(stop) => {
                let row = &self.rows[index];
                let change = edit::pick(row, self.store.document(), self.facts.base_size, stop);
                self.apply(change);
            }
            Press::Remove => {
                if let Some(at) = self.rows[index].favourite {
                    self.requests.push(Request::RemoveFavourite(at));
                }
            }
            Press::ResetTag(slot) => self.reset_tag_name(slot),
            Press::Drag(rows) if pages::column_grip(&self.rows[index]) => {
                let change = edit::move_column(&self.rows[index], self.store.document(), rows);
                self.apply(change);
            }
            Press::Drag(rows) => {
                let Some(from) = self.rows[index].favourite else {
                    return;
                };
                let last = self
                    .rows
                    .iter()
                    .filter(|row| row.kind == Kind::Favourite)
                    .count()
                    .saturating_sub(1) as isize;
                let to = (from as isize + rows).clamp(0, last) as usize;
                if to != from {
                    self.requests.push(Request::MoveFavourite { from, to });
                }
            }
        }
    }

    /// A click on a rail section: the rail takes the keys and the section opens.
    pub fn choose(&mut self, section: &'static str) {
        self.query = None;
        self.results.clear();
        self.side = Side::Rail;
        self.show_section(section);
    }

    pub(super) fn write(&mut self, patch: &Json) {
        self.save_error = self.store.write(patch).err();
        self.rebuild();
        self.reveal();
    }

    fn apply(&mut self, change: Edit) {
        match change {
            Edit::None => {}
            Edit::Patch(patch) => self.write(&patch),
            Edit::Open(section) => self.show_section(section),
            Edit::Host(id) if id == "keyboardSheet" => {
                self.requests.push(Request::Close);
                self.requests.push(Request::OpenSheet);
            }
            Edit::Host(id) if id == "startFolder" => {
                self.choose_start_folder(&self.facts.pane_path.clone())
            }
            Edit::Host(id) => self.requests.push(Request::Host(id)),
        }
    }

    /// Chosen folder: the folder start mode and this path, in one write, and only with a place behind the panel.
    pub fn choose_start_folder(&mut self, path: &str) {
        // Recent and other virtual views are not a folder a window can start in.
        if !flea::uistate::is_a_place(path) {
            return;
        }
        self.write(&edit::start_folder(path));
    }

    pub fn activate(&mut self, index: usize) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        if row.kind == Kind::TagName {
            self.begin_tag_edit(index);
            return;
        }
        let change = edit::activate(
            self.section,
            row,
            self.store.document(),
            self.facts.base_size,
        );
        self.apply(change);
    }

    pub fn step(&mut self, index: usize, direction: i32) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let change = edit::step(row, self.store.document(), self.facts.base_size, direction);
        self.apply(change);
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}
