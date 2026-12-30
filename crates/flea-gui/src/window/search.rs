//! The production pane owns SR1; its effects join the existing navigation and backend queues.
use super::startup::View;
use crate::{
    g2::file_search::{Host, HostPane, Search},
    pane::swap::Options,
    state::Shell,
};
use flea::ui_logic_file_search::{Kind, Scope};
use gpui::{ClipboardItem, ClipboardKind::Standard, Context, KeyDownEvent, Window};

#[path = "search_empty.rs"]
pub(crate) mod empty;
#[path = "search_header.rs"]
mod header;
#[path = "search_keys.rs"]
pub(crate) mod keys;
#[path = "search_observe.rs"]
mod observe;
pub(crate) use observe::{Draw, QueryReader};
#[cfg(test)]
#[path = "search_chrome_tests.rs"]
mod chrome_tests;
#[cfg(test)]
#[path = "search_contents_tests.rs"]
mod contents_tests;
#[cfg(test)]
#[path = "enter_once_tests.rs"]
mod enter_once_tests;
#[cfg(test)]
#[path = "search_exit_tests.rs"]
mod exit_tests;
#[cfg(test)]
#[path = "search_grid_tests.rs"]
mod grid_tests;
#[cfg(test)]
#[path = "../g2/file_search/i50_query_host_tests.rs"]
mod i50_query_host_tests;
#[cfg(test)]
#[path = "search_keep_tests.rs"]
mod keep_tests;
#[cfg(test)]
#[path = "search_presented_tests.rs"]
mod presented_tests;
#[cfg(test)]
#[path = "search_root_tests.rs"]
mod root_tests;
#[cfg(test)]
#[path = "search_scope_tests.rs"]
mod scope_tests;
#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;

#[path = "search_contents.rs"]
mod contents;
#[path = "search_host.rs"]
pub(crate) mod host;
#[path = "search_keep.rs"]
mod keep;
#[path = "search_lines.rs"]
mod lines;
pub(crate) use keep::Kept;
#[path = "search_tag.rs"]
mod tag;
pub(crate) use host::Runtime;
use host::{first_search_count, Effect, Pending};
impl Shell {
    pub(crate) fn search_update(
        &mut self,
        side: usize,
        clipboard: Option<String>,
        change: impl FnOnce(&mut Search, &mut dyn Host),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_update_from(side, clipboard, true, change, window, cx);
    }

    pub(super) fn search_update_from(
        &mut self,
        side: usize,
        clipboard: Option<String>,
        from_user: bool,
        change: impl FnOnce(&mut Search, &mut dyn Host),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        let path = host.path.clone();
        let home = std::env::var("HOME").unwrap_or_default();
        let cursor = host
            .pane
            .held
            .row(host.pane.cursor)
            .map(|row| row.name.clone());
        let mut pending = Pending {
            pane: HostPane {
                path: &path,
                home: &home,
                hidden: host.nav.folders.borrow().hidden,
                count: first_search_count(host, self.view),
                listing: host.pane.held.listing,
                drawn_start: host.pane.held.start,
                drawn_count: host.pane.held.rows.len(),
                sizes: 0,
                cursor_name: cursor.as_deref(),
                recent: None,
                now: host.pane.now(),
            },
            clipboard,
            effects: Vec::new(),
            session: None,
        };
        let session = &host.search.owner.session;
        let before = (session.mode, session.scope, session.kind, session.leaving);
        let was = (host.search.owner.active(), session.kind);
        change(&mut host.search.owner, &mut pending);
        if let Some(session) = pending.session {
            if session.drops(host.search.rows_generation) {
                host.search.kept = None;
            }
            host.pane.swap.publish_search(session, pending.pane.count);
        }
        let mut relisted = false;
        let mut send_failed = false;
        if host.search.owner.active() && !was.0 {
            let in_place = super::outline::opens_in_place(&self.launch.settings.data);
            if let Err(error) = super::outline::yield_to_strip(host, in_place) {
                host.stopped = true;
                send_failed = true;
                host.record_error(error, &self.locale);
            }
        }
        for effect in pending.effects {
            match effect {
                Effect::Send(line) => {
                    let line =
                        tag::resolve_line(line, &self.launch.settings.data, &self.locale.catalog);
                    if let Some(backend) = &host.backend
                        && let Err(error) = backend.line(line)
                    {
                        host.stopped = true;
                        send_failed = true;
                        host.record_error(error, &self.locale);
                    }
                }
                Effect::Clipboard(text) => {
                    cx.write_clipboard(Standard, ClipboardItem::new_string(text))
                }
                Effect::Relist(path, select, relist) => {
                    host.select = (!select.is_empty()).then_some(select);
                    if !relist {
                        host.nav.pending_select = host.select.clone();
                        // A reveal lands on its own row, even in the folder the search left.
                        if host.select.is_some() {
                            host.search.origin_path = None;
                        }
                    }
                    // A search's exit under Recent lists the history again, and a reveal leaves Recent for its folder.
                    if host.recent.on && relist {
                        let _ = host
                            .nav
                            .list_paths(&mut host.pane, &host.recent.paths, true);
                    } else {
                        host.leave_recent();
                        let _ = host.nav.open_without_history(
                            &mut host.pane,
                            &path,
                            Options {
                                supersede: true,
                                hold_walk: true,
                                relist,
                                ..Options::default()
                            },
                            None,
                            false,
                        );
                    }
                    relisted = true;
                }
                Effect::Reset => {
                    host.pane.swap.rows_at = 0;
                }
                Effect::Settle => {}
            }
        }
        let active = host.search.owner.active();
        host.nav.gate.search = active;
        let kind = host.search.owner.session.kind;
        // A contents result is a List block (HIG search-contents); a names search keeps Grid's tiles.
        let mut next = None;
        if active && was != (true, kind) {
            match kind {
                Kind::Contents if self.view == View::Grid => next = Some(View::List),
                Kind::Names if host.search.origin == Some(View::Grid) => next = Some(View::Grid),
                _ => {}
            }
        }
        if let Some(view) = host.search.origin.take_if(|_| !active) {
            host.return_search_scroll();
            if self.view == View::List || self.view == view {
                next = Some(view);
            }
        }
        let session = &host.search.owner.session;
        // A user's search change or exit outranks earlier opens and shortcuts; its listing landing never counts again.
        if from_user && (session.mode, session.scope, session.kind, session.leaving) != before {
            host.pane.moves += 1;
            self.user_keys.goto.cancel_side(side);
        }
        if let Some(next) = next.filter(|next| *next != self.view || *next == View::Grid) {
            self.set_view(next, window, cx);
        }
        if send_failed {
            self.search_landed(side, true, window, cx);
            return;
        }
        if relisted {
            self.run_navigation(side, window, cx);
        }
        self.arm_transition(side, window, cx);
        cx.notify();
    }

    pub(crate) fn search_action(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input_blocked(cx) {
            return false;
        }
        let side = self.focus_side;
        let Some(host) = self.panes[side].as_mut() else {
            return false;
        };
        if (host.search.owner.active() || host.pane.state.search)
            && matches!(action, "filter" | "sortNext" | "sortReverse")
        {
            return true;
        }
        // Ctrl+G opens like f, already in contents; it does nothing until the contents producer is wired.
        let opens = action == "search"
            || (action == "searchContents" && host.search.owner.session.wire.contents);
        if host.stopped
            || host.backend.is_none()
            || (!opens && !(action == "reveal" && host.search.owner.active()))
        {
            return false;
        }
        // A raw filename the producer could not name exactly is never revealed from its display text.
        if action == "reveal"
            && !host
                .search
                .owner
                .operable(host.pane.held.listing, host.pane.cursor)
        {
            return true;
        }
        if opens && !host.search.owner.active() {
            if host.pane.busy() {
                return true;
            }
            host.cancel_pending_input();
            // Each fresh open starts here; Home and wider scopes belong to the current search.
            host.search.owner.session.scope = Scope::Folder;
            // Every view keeps itself: Columns per HIG cols4-hero-search, Grid's tiles per v0.3.12 GridArea.
            host.search
                .left_from(self.view, &host.path, host.pane.scroll_y);
        }
        if opens {
            self.close_jump_if_up(side, cx);
        }
        self.as_user_input(cx, |shell, cx| {
            let act = |search: &mut Search, host: &mut dyn Host| {
                search.action(action, host);
            };
            shell.search_update(side, None, act, window, cx)
        });
        window.focus(&self.focus, cx);
        true
    }

    /// The newest generation's rows landed: an Enter that came before them acts on the highlighted result now.
    pub(crate) fn search_rows_landed(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let Some(generation) = host.search.enter_after else {
            return;
        };
        if host
            .search_scene()
            .is_some_and(|(drawn, _)| drawn == generation)
        {
            host.search.enter_after = None;
            if side == self.focus_side && self.enter_replay_open(window, cx) {
                self.search_enter_row(side, &crate::window::filter::plain_enter(), window, cx);
            }
        }
    }

    // The committed line's Enter, run again through the listing so a file opens in its default app and a folder goes in.
    fn search_enter_row(
        &mut self,
        side: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let owner = &host.search.owner;
        if !owner.active()
            || owner.typing()
            || owner.session.leaving
            || owner.session.query.is_empty()
        {
            return;
        }
        if host.search_scene().is_none() {
            host.search.enter_after = Some(owner.session.stamps.r#gen);
            return;
        }
        if host.pane.held.row(host.pane.cursor).is_some()
            || host.input.scroll_cursor == crate::input::ScrollCursor::Keep
        {
            self.key(event, window, cx);
        }
    }

    pub(crate) fn search_leave(
        &mut self,
        side: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_leave_from(side, true, window, cx);
    }

    pub(super) fn search_leave_from(
        &mut self,
        side: usize,
        from_user: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panes[side]
            .as_ref()
            .is_some_and(|host| host.search.owner.active() && !host.search.owner.session.leaving)
        {
            return;
        }
        if from_user {
            self.search_update(side, None, |search, host| search.leave(host), window, cx);
        } else {
            self.search_update_async(side, None, |search, host| search.leave(host), window, cx);
        }
    }
}
