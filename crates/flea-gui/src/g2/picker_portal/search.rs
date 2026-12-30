//! The shared Search session over the chooser's own listing and acceptance.
use super::Picker;
use crate::{
    g2::file_search::{strip::StripState, Host, HostPane, Search, StripKey},
    list::{pane::Held, Typeface},
    window::search::{
        host::{Effect, Pending},
        keys::leaves_line,
    },
};
use flea::{
    json::{escape, field_str},
    ui_logic_file_search::{Kind, Mode, Scope, Wire},
    ui_logic_picker_portal as logic,
};
use gpui::{ClipboardItem, Context, KeyDownEvent, Window};
use std::{cell::RefCell, rc::Rc};

pub(super) struct Runtime {
    pub owner: Search,
    pub strip: Rc<RefCell<StripState>>,
    pub input: Option<gpui::Entity<super::search_strip::Input>>,
    pub view: Option<gpui::Entity<super::search_strip::Strip>>,
    pub enter_after: Option<u64>,
    pub enter_window: Option<(usize, usize)>,
    pub cursor_window: Option<(usize, usize)>,
    pub landed: Option<u64>,
    pub listed: Option<(String, usize, usize)>,
    restore_grid: bool,
    names_open: bool,
    clock: std::time::Instant,
}

impl Runtime {
    pub fn new(face: Typeface) -> Self {
        let mut owner = Search::new(Wire {
            contents: true,
            ..Wire::default()
        });
        owner.session.home_scope = flea::ui_logic_file_search::HomeScope::AnyFolder;
        Self {
            owner,
            strip: Rc::new(RefCell::new(StripState::new(face))),
            input: None,
            view: None,
            enter_after: None,
            enter_window: None,
            cursor_window: None,
            landed: None,
            listed: None,
            restore_grid: false,
            names_open: false,
            clock: std::time::Instant::now(),
        }
    }

    pub fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64 + 1
    }

    pub fn current(&self) -> bool {
        !self.owner.session.owes_relist() || self.landed == Some(self.owner.session.r#gen)
    }

    pub fn clear_cursor_window(&mut self) {
        self.cursor_window = None;
        self.enter_window = None;
    }

    pub fn operable(&self, held: &Held, row: usize) -> bool {
        self.current()
            && (self.owner.session.query.is_empty() || self.owner.operable(held.listing, row))
    }
}

impl Picker {
    pub(super) fn search_update(
        &mut self,
        clipboard: Option<String>,
        change: impl FnOnce(&mut Search, &mut dyn Host),
        cx: &mut Context<Self>,
    ) {
        let view = self.browse.listing.read(cx);
        let held = view.listing().held();
        let home = self.browse.home.clone();
        let path = if logic::is_recent(&self.listing.location) {
            home.clone()
        } else {
            self.listing.location.clone()
        };
        let row = held.row(self.listing.cursor);
        let mut pending = Pending {
            pane: HostPane {
                path: &path,
                home: &home,
                hidden: self.show_hidden(),
                count: view.window_size(),
                listing: held.listing,
                drawn_start: held.start,
                drawn_count: held.rows.len(),
                sizes: 0,
                cursor_name: row.map(|row| row.name.as_str()),
                recent: None,
                now: self.search.now(),
            },
            clipboard,
            effects: Vec::new(),
            session: None,
        };
        let previous = self.search.owner.session.r#gen;
        let kind = self.search.owner.session.kind;
        change(&mut self.search.owner, &mut pending);
        let session = &mut self.search.owner.session;
        let changed_query = previous != session.r#gen;
        if changed_query || session.mode == Mode::Typing {
            self.search.enter_after = None;
            self.search.enter_window = None;
        }
        if changed_query {
            self.search.listed = None;
            self.search.cursor_window = None;
            if session.kind == Kind::Contents && !session.query.is_empty() {
                session.running = true;
            }
        }
        if session.kind == Kind::Contents && kind != Kind::Contents {
            self.search.restore_grid = self.browse.listing.read(cx).view_mode() == "grid";
            if self.search.restore_grid {
                self.set_view("list", cx);
            }
        } else if kind == Kind::Contents
            && session.kind != Kind::Contents
            && std::mem::take(&mut self.search.restore_grid)
        {
            self.set_view("grid", cx);
        }
        if changed_query {
            self.selection_reset();
        }
        let mut navigate = None;
        for effect in pending.effects {
            match effect {
                Effect::Send(line) => self.search_send(line, cx),
                Effect::Clipboard(text) => cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string(text),
                ),
                Effect::Relist(path, select, restore) => navigate = Some((path, select, restore)),
                Effect::Reset | Effect::Settle => {}
            }
        }
        if let Some((path, select, restore)) = navigate {
            let path = if restore {
                self.listing.location.clone()
            } else {
                path
            };
            self.open_search_destination(&path, select, cx);
        }
        self.refresh_search_strip(cx);
    }

    fn search_send(&mut self, mut line: String, cx: &gpui::App) {
        let mut command = field_str(&line, "c").unwrap_or_default();
        if matches!(command.as_str(), "searchopen" | "searchcontents") {
            self.search.clear_cursor_window();
        }
        if command == "searchcontents" && self.search.owner.session.query.is_empty() {
            let session = &self.search.owner.session;
            line = flea::ui_logic_file_search::Request::Query {
                query: String::new(),
                r#gen: session.r#gen,
                count: self.browse.listing.read(cx).window_size(),
                sizes: 0,
            }
            .line();
            command = "searchquery".into();
        }
        if command == "searchquery" && !self.search.names_open {
            let session = &self.search.owner.session;
            if let Some(scope) = session.root(&session.from, &self.browse.home) {
                self.search_send(
                    flea::ui_logic_file_search::Request::Open {
                        scope,
                        folder: session.from.clone(),
                        hidden: self.show_hidden(),
                    }
                    .line(),
                    cx,
                );
            }
        }
        if matches!(
            command.as_str(),
            "searchopen" | "searchquery" | "searchcontents"
        ) {
            let (globs, mimes) =
                flea::ui_logic_picker_listing::filter_request(self.chip_filter().as_ref());
            let array = |values: Vec<String>| {
                values
                    .iter()
                    .map(|value| format!("\"{}\"", escape(value)))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let dirs = logic::folder_mode(&self.req);
            line.insert_str(
                line.len() - 1,
                &format!(
                    r#","pickerGlobs":[{}],"pickerMimes":[{}],"pickerDirectories":{dirs}"#,
                    array(globs),
                    array(mimes),
                ),
            );
            if command != "searchquery" {
                self.search.names_open = command == "searchopen";
            }
        }
        self.send_listing(&self.listing_request(line, cx));
    }

    fn open_search_destination(&mut self, path: &str, select: String, cx: &mut Context<Self>) {
        self.drop_paste(cx);
        self.browse.route.leaf.clear();
        self.browse.route.select_only = !select.is_empty();
        self.browse.route.leaf = select;
        self.browse.route.leaf_parent = path.to_owned();
        self.open_folder(path, cx);
    }

    pub(super) fn search_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            "reveal" => {
                if self.search.owner.session.mode != Mode::Results {
                    return false;
                }
                let listing = self.browse.listing.read(cx).listing();
                let held = listing.held();
                if let Some(row) = held.row(listing.cursor())
                    && self.search.operable(&held, listing.cursor())
                {
                    let path = listing.row_path(&row.name);
                    let parent = flea::ui_logic_picker_listing::parent_of(&path).to_owned();
                    self.open_search_destination(&parent, path, cx);
                }
            }
            "search" | "searchContents" => {
                if self.backend_unavailable()
                    || self.folder_busy()
                    || self.browse.refresh.is_some()
                    || self.accept_state().submitting()
                {
                    return true;
                }
                if !self.search.owner.active() {
                    if self.browse.listing.read(cx).listing().is_pending() {
                        return true;
                    }
                    self.find_escape(cx);
                    self.search.owner.session.scope = Scope::Folder;
                }
                self.browse.focus_filename = false;
                window.focus(&self.focus, cx);
                self.search_update(
                    None,
                    |search, host| {
                        search.action(action, host);
                    },
                    cx,
                );
            }
            _ => return false,
        }
        true
    }

    pub(super) fn search_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.search.owner.active() || self.chrome.menu_view.is_some() {
            return false;
        }
        if !self.focus.is_focused(window) {
            return false;
        }
        let key = StripKey::from_event(event);
        let entry = self.search.owner.entry.borrow();
        let marked = entry.marked.is_some();
        let leaves = !marked
            && leaves_line(
                &self.chrome.preset,
                event,
                window.modifiers(),
                entry.copyable().is_none(),
            );
        drop(entry);
        if matches!(key, StripKey::Escape) && !marked {
            return self.search_exit(cx);
        }
        if !self.search.owner.typing() || leaves {
            return false;
        }
        let enter = matches!(key, StripKey::Enter);
        let held = crate::window::input::modifiers(event.keystroke.modifiers);
        // Shift+Enter commits a query and leaves the row alone; a folder chooser keeps it for choosing, so there the line stays.
        let accepts = held == flea::keys::SHIFT
            && !logic::folder_mode(&self.req)
            && self.search.owner.session.live();
        if enter && held != 0 && !accepts {
            return true;
        }
        let clip = matches!(key, StripKey::Paste)
            .then(|| {
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .and_then(|item| item.text())
            })
            .flatten();
        self.search_update(clip, |search, host| search.key_event(event, host), cx);
        if enter && held == 0 && !marked && self.search.owner.session.mode == Mode::Results {
            self.search_enter(cx);
        }
        true
    }

    pub(super) fn search_enter(&mut self, cx: &mut Context<Self>) {
        let generation = self.search.owner.session.r#gen;
        let held = self.browse.listing.read(cx).listing().held();
        let cursor = self.listing.cursor;
        if self.search.landed == Some(generation) {
            if held.row(cursor).is_some() {
                self.activate_row(cursor, cx);
            } else if self.search.cursor_window == Some((held.listing, cursor)) {
                self.search.enter_window = self.search.cursor_window;
            }
        } else if self.search.owner.session.running
            || self.search.owner.session.answered != generation
        {
            self.search.enter_after = Some(generation);
        }
    }

    pub(super) fn search_exit(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.search.owner.active() {
            return false;
        }
        let select = self.search.owner.session.pending_select.clone();
        let relist = self.search.owner.session.owes_relist();
        self.search_abandon(cx);
        if relist {
            let path = self.listing.location.clone();
            let select = if logic::is_recent(&path) {
                String::new()
            } else {
                select
            };
            self.open_search_destination(&path, select, cx);
        }
        true
    }

    pub(super) fn search_abandon(&mut self, cx: &mut Context<Self>) {
        if !self.search.owner.active() {
            return;
        }
        self.popup_menu.close();
        self.search_update(None, Search::close_now, cx);
        self.search.names_open = false;
        self.search.landed = None;
        self.search.listed = None;
        self.search.enter_after = None;
        self.search.clear_cursor_window();
    }
}
