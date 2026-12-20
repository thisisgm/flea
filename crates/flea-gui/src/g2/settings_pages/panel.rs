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

/// What a pointer pressed on a pane row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Row,
    Step,
    Pick(usize),
    Remove,
    /// A favourite's or a shown column's grip released this many rows from where it was pressed.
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
    /// None while the search field is closed; Some with the typed text while it is open.
    pub query: Option<String>,
    /// The highlighted result while a query stands, counted across every group's hits.
    pub hit: usize,
    /// The results' scroll while a query stands, and their drawn height that holds it.
    pub results_scroll: f32,
    pub results_height: f32,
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
    /// The pane's inside as last laid out, and each row's line count as the window shaped it.
    pub pane: (f32, f32),
    pub lines: Vec<usize>,
    /// The text size every row and the card measure at.
    pub scale: Scale,
    /// View's height, which sets the card's, so the card keeps one height whichever section is open.
    pub view_height: f32,
    /// A favourite's or a shown column's grip held down: its row and where the press began.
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
            query: None,
            hit: 0,
            results_scroll: 0.,
            results_height: 0.,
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
        let held = self.rows.get(self.cursor).map(|row| row.id.clone());
        self.rows = self.section_rows(self.section);
        self.view_height = geometry::heights(&self.section_rows("view"), &[], self.scale)
            .iter()
            .sum();
        // A write can reorder the rows, as a moved or toggled column does: the cursor keeps its row.
        self.cursor = held
            .filter(|id| !id.is_empty())
            .and_then(|id| self.rows.iter().position(|row| row.id == id))
            .unwrap_or_else(|| self.cursor.min(self.rows.len().saturating_sub(1)));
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
        self.section = id;
        self.rebuild();
        self.cursor = first_row(&self.rows);
        self.scroll = 0.;
        self.reveal();
    }

    /// Each row's height: shaped hint and colliding label lines once drawn, a monospace estimate before.
    pub fn heights(&self) -> Vec<f32> {
        if self.lines.len() == self.rows.len() {
            return geometry::heights(&self.rows, &self.lines, self.scale);
        }
        let lines: Vec<usize> = self
            .rows
            .iter()
            .map(|row| match row.kind {
                Kind::Hint if !row.elide_right => {
                    let s = self.scale;
                    let (size, inset) = if row.footer {
                        (s.line(12.), 2. * s.of(geometry::PAD_X))
                    } else {
                        (s.line(12.), s.label_x() + s.of(geometry::PAD_X))
                    };
                    geometry::estimated_lines(
                        &row.label.resolve(&self.catalog),
                        size,
                        self.pane.0 - inset,
                    )
                }
                _ => 1,
            })
            .collect();
        geometry::heights(&self.rows, &lines, self.scale)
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
        if pane != self.pane || lines != self.lines {
            self.pane = pane;
            self.lines = lines;
            self.reveal();
        }
    }

    pub(crate) fn reveal(&mut self) {
        self.scroll = geometry::reveal(
            &self.rows,
            &self.heights(),
            self.cursor,
            self.scroll,
            self.pane.1,
            self.scale,
        );
    }

    /// A press on a row, a chevron, a segment cell or a ruler tick, each the writer its key reaches.
    pub fn press(&mut self, index: usize, target: Press) {
        if !self.rows.get(index).is_some_and(focusable) {
            return;
        }
        self.side = Side::Pane;
        self.cursor = index;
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
            Press::Drag(rows) if self.rows[index].id.starts_with("column:") => {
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

    /// A held grip released `travel` pixels from its press, in rows of its own kind: a favourite stands taller than a check row.
    pub fn grip_rows(&self, index: usize, travel: f32) -> isize {
        let row = match self.rows.get(index).map(|row| row.kind) {
            Some(Kind::Favourite) | None => self.scale.even(geometry::FAVOURITE_H),
            Some(kind) => self.scale.control_row(kind),
        };
        (travel / row).round() as isize
    }

    /// A click on a rail section: the rail takes the keys and the section opens.
    pub fn choose(&mut self, section: &'static str) {
        self.query = None;
        self.results.clear();
        self.side = Side::Rail;
        self.show_section(section);
    }

    fn write(&mut self, patch: &Json) {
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
