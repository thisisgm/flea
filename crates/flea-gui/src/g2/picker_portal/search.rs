//! Recursive search in the picker: reuses the main window's file_search session over the picker listing.
use super::picker::Picker;
use super::search_input::SearchInput;
use super::search_view::SearchStripView;
use crate::g2::file_search::{self, Host, HostPane, Search, StripKey};
use crate::list::Typeface;
use flea::{
    ui_logic_file_search::{Scope, Wire},
    ui_logic_picker_portal as logic,
};
use gpui::{AnyView, AppContext, ClipboardItem, Context, Entity, Window};
use std::{cell::RefCell, rc::Rc, time::Instant};

pub struct SearchState {
    pub owner: Search,
    pub(super) strip: Rc<RefCell<file_search::strip::StripState>>,
    pub(super) view: Option<Entity<SearchStripView>>,
    pub(super) input: Option<Entity<SearchInput>>,
    pub(super) pending_listed: Option<(u64, String, usize)>,
    pub(super) rows_gen: u64,
    pub(super) enter_after: Option<u64>,
    started: Instant,
}

impl SearchState {
    pub fn new(typeface: Typeface) -> Self {
        Self {
            owner: Search::new(Wire::default()),
            strip: Rc::new(RefCell::new(file_search::strip::StripState::new(typeface))),
            view: None,
            input: None,
            pending_listed: None,
            rows_gen: 0,
            enter_after: None,
            started: Instant::now(),
        }
    }

    pub fn active(&self) -> bool {
        self.owner.active()
    }

    pub fn typing(&self) -> bool {
        self.owner.typing()
    }

    pub fn live(&self) -> bool {
        self.owner.session.live()
    }

    pub(super) fn now(&self) -> u64 {
        (self.started.elapsed().as_millis() as u64).max(1)
    }
}

enum SearchEffect {
    Send(String),
    Clipboard(String),
    LeaveRecent(String),
    ResetLanded,
    Relist { path: String, select: String },
}

struct Pending<'a> {
    pane: HostPane<'a>,
    clipboard: Option<String>,
    effects: Vec<SearchEffect>,
}

impl Host for Pending<'_> {
    fn pane(&self) -> HostPane<'_> {
        self.pane
    }
    fn send(&mut self, line: String) {
        self.effects.push(SearchEffect::Send(line));
    }
    fn leave_recent(&mut self, path: &str) {
        self.effects.push(SearchEffect::LeaveRecent(path.into()));
    }
    fn reset_landed(&mut self) {
        self.effects.push(SearchEffect::ResetLanded);
    }
    fn relist(&mut self, path: &str, select: &str) {
        self.effects.push(SearchEffect::Relist {
            path: path.into(),
            select: select.into(),
        });
    }
    fn reveal(&mut self, folder: &str, select: &str) {
        self.effects.push(SearchEffect::Relist {
            path: folder.into(),
            select: select.into(),
        });
    }
    fn restart_settle(&mut self) {}
    fn clipboard_text(&self) -> Option<String> {
        self.clipboard.clone()
    }
    fn write_clipboard_text(&mut self, text: String) {
        self.effects.push(SearchEffect::Clipboard(text));
    }
    fn publish(&mut self, _: crate::pane::swap::Session) {}
}

impl Picker {
    fn attach_search_filter(&self, mut line: String) -> String {
        if !line.contains(r#""c":"searchopen""#) {
            return line;
        }
        let Some(filter) = self.chip_filter() else {
            return line;
        };
        let (globs, mimes) = flea::ui_logic_picker_listing::filter_request(Some(&filter));
        if globs.is_empty() && mimes.is_empty() {
            return line;
        }
        let encode = |items: &[String]| {
            items
                .iter()
                .map(|item| format!("\"{}\"", flea::json::escape(item)))
                .collect::<Vec<_>>()
                .join(",")
        };
        let extra = format!(
            r#","pickerGlobs":[{}],"pickerMimes":[{}]"#,
            encode(&globs),
            encode(&mimes)
        );
        if line.ends_with('}') {
            line.insert_str(line.len() - 1, &extra);
        }
        line
    }

    pub(super) fn search_update(
        &mut self,
        clipboard: Option<String>,
        change: impl FnOnce(&mut Search, &mut dyn Host),
        cx: &mut Context<Self>,
    ) {
        let path = self.listing.location.clone();
        let home = self.browse.home.clone();
        let hidden = self.show_hidden();
        let (count, listing, cursor_name) = {
            let view = self.browse.listing.read(cx);
            let held = view.listing().held();
            let cursor = view.listing().cursor();
            let name = cursor
                .checked_sub(held.start)
                .and_then(|at| held.rows.get(at))
                .map(|row| row.name.clone());
            (
                view.window_size().max(super::browse::FIRST),
                held.listing,
                name,
            )
        };
        let recent = logic::is_recent(&path).then_some(home.as_str());
        let now = self.search.now();
        let mut pending = Pending {
            pane: HostPane {
                path: &path,
                home: &home,
                hidden,
                count,
                listing,
                sizes: 0,
                cursor_name: cursor_name.as_deref(),
                recent,
                now,
            },
            clipboard,
            effects: Vec::new(),
        };
        change(&mut self.search.owner, &mut pending);
        let mut send_failed = false;
        for effect in pending.effects {
            match effect {
                SearchEffect::Send(line) => {
                    let line = self.attach_search_filter(line);
                    if !self.send_listing(&line) {
                        send_failed = true;
                    }
                }
                SearchEffect::Clipboard(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                SearchEffect::ResetLanded => {
                    self.search.rows_gen = 0;
                    self.search.pending_listed = None;
                    self.search.enter_after = None;
                }
                SearchEffect::LeaveRecent(folder) => {
                    self.browse.listing.update(cx, |view, _| view.open(&folder));
                    self.sync_facts(cx);
                }
                SearchEffect::Relist { path, select } => {
                    self.open_folder(&path, cx);
                    if !select.is_empty() {
                        self.arm_select(&path, &select);
                    }
                }
            }
        }
        if send_failed {
            self.search_landed(true, cx);
            return;
        }
        self.search_refresh(cx);
        cx.notify();
    }

    pub(super) fn search_commit_query(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.search_update(
            None,
            |search, host| search.commit_query(generation, host),
            cx,
        );
    }

    pub(super) fn search_click_scope(&mut self, cx: &mut Context<Self>) {
        if self.answered() || self.backend_unavailable() || self.accept_state().submitting() {
            return;
        }
        self.search_update(None, |search, host| search.click_scope(host), cx);
    }

    pub(super) fn search_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.search.active() && matches!(action, "filter" | "sortNext" | "sortReverse") {
            return true;
        }
        if action == "search" {
            if self.answered() || self.backend_unavailable() || self.accept_state().submitting() {
                return true;
            }
            if !self.search.active() {
                if self.browse.listing.read(cx).listing().is_pending() {
                    return true;
                }
                self.find_abandon(cx);
                self.search.owner.session.scope = Scope::Folder;
            }
            self.search_update(
                None,
                |search, host| {
                    search.action("search", host);
                },
                cx,
            );
            window.focus(&self.focus, cx);
            return true;
        }
        if action == "reveal" && self.search.active() {
            self.search_update(
                None,
                |search, host| {
                    search.action("reveal", host);
                },
                cx,
            );
            return true;
        }
        false
    }

    pub(super) fn search_commit(&mut self, cx: &mut Context<Self>) {
        if self.search.typing() {
            self.search_update(None, Search::commit_result_press, cx);
        }
    }

    pub(super) fn search_leave(&mut self, cx: &mut Context<Self>) {
        self.search.enter_after = None;
        self.search.pending_listed = None;
        if self.search.active() && !self.search.owner.session.leaving {
            self.search_update(None, |search, host| search.leave(host), cx);
        }
    }

    pub(super) fn search_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.search.active() {
            return false;
        }
        self.search.enter_after = None;
        self.search_update(None, |search, host| search.key(StripKey::Escape, host), cx);
        true
    }

    pub(super) fn search_landed(&mut self, failed: bool, cx: &mut Context<Self>) {
        if !self.search.active() {
            return;
        }
        if !failed && !self.search.owner.session.leaving {
            return;
        }
        self.search_update(
            None,
            |search, host| {
                if failed {
                    search.leave(host);
                    search.listing_failed(host);
                }
                search.landed(host);
            },
            cx,
        );
    }

    pub(super) fn search_refresh(&mut self, cx: &mut Context<Self>) {
        let active = self.search.active();
        let searching = self.search.live();
        let query = self.search.owner.session.query.clone();
        let strip = if active {
            let picker = cx.entity().downgrade();
            let view = self
                .search
                .view
                .get_or_insert_with(|| cx.new(|_| SearchStripView::new(picker)))
                .clone();
            view.update(cx, |_, cx| cx.notify());
            Some(AnyView::from(view))
        } else {
            self.search.input = None;
            None
        };
        self.browse.listing.update(cx, |view, cx| {
            view.set_search_strip(searching, &query, strip);
            cx.notify();
        });
    }
}
