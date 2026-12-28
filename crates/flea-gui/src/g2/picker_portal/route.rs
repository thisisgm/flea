//! The typed-path route on the picker: a committed line is peeked, a folder opens, a file is located then activated.
use super::picker::Picker;
use super::refresh::RefreshTarget;
use crate::g2::picker_listing::route::{self, Located, Peeked, RouteHost};
use crate::path::view::Out;
use crate::path::{answer, Said};
use flea::json::escape;
use flea::jsondoc::Json;
use flea::ui_logic_picker_portal as logic;
use gpui::Context;

// The route's answers, carried out on the picker with its context.
struct Host<'a, 'b> {
    picker: &'a mut Picker,
    cx: &'a mut Context<'b, Picker>,
}

impl RouteHost for Host<'_, '_> {
    fn open_folder(&mut self, path: String) {
        self.picker.open_folder(&path, self.cx);
    }
    fn locate_file(&mut self, path: String) {
        self.picker
            .send_listing(&format!(r#"{{"c":"locate","path":"{}"}}"#, escape(&path)));
    }
    fn move_cursor(&mut self, index: usize) {
        self.picker.move_cursor(index, self.cx);
    }
    fn activate_row(&mut self, index: usize) {
        self.picker.activate_row(index, self.cx);
    }
    fn say_route(&mut self, said: Said, loud: bool) {
        self.picker.chrome.reopen_path = true;
        let text = said.text(&self.picker.locale.catalog);
        self.picker.say(text, loud, self.cx);
    }
}

fn number(document: &Json, key: &str) -> Option<i64> {
    match document.get(key) {
        Some(Json::Num(value)) => value.parse().ok(),
        _ => None,
    }
}

impl Picker {
    fn host<'a, 'b>(&'a mut self, cx: &'a mut Context<'b, Self>) -> Host<'a, 'b> {
        Host { picker: self, cx }
    }

    // Every listing of the leaf's folder renumbers its rows, so the leaf is located afresh.
    pub(super) fn relocate(&mut self) {
        let route = &mut self.browse.route;
        if route.leaf.is_empty() {
            return;
        }
        if route.leaf_parent != self.listing.location {
            route.leaf.clear();
            route.pasted = false;
            return;
        }
        route.leaf_index = -1;
        let mut line = format!(r#"{{"c":"locate","path":"{}"}}"#, escape(&route.leaf));
        if let Some(refresh) = &self.browse.refresh {
            let generation = refresh.listing.generation();
            line.insert_str(line.len() - 1, &format!(",\"pickerGen\":{generation}"));
        }
        self.send_listing(&line);
    }

    pub(super) fn take_leaf(&mut self, cx: &mut Context<Self>) {
        let route = &self.browse.route;
        if self.listing.failed {
            self.browse.route.leaf = route::leaf_on_listing_failed(&route.leaf, true).to_owned();
            self.browse.route.pasted = false;
            return;
        }
        let held = self.browse.listing.read(cx).listing().held();
        let index = usize::try_from(route.leaf_index).ok();
        let holds = index.is_some_and(|at| held.row(at).is_some());
        if let Some(index) = route::take_row(&route.leaf, route.leaf_index, holds) {
            self.browse.route.leaf.clear();
            self.browse.route.leaf_index = -1;
            let pasted = std::mem::take(&mut self.browse.route.pasted);
            if !std::mem::take(&mut self.browse.route.select_only) {
                self.host(cx).activate_row(index);
            } else if pasted && self.refresh_target_missing() {
                self.browse.refresh_target = RefreshTarget::Ready;
                self.sync_facts(cx);
            }
        }
    }

    // A count-zero peek answers a committed line; a peek with rows is Tab's, and goes back to the shared entry.
    pub(super) fn peeked(&mut self, document: &Json, cx: &mut Context<Self>) {
        if number(document, "first").unwrap_or(0) > 0 {
            let (Some(answer), Some(window)) = (answer(document), self.browse.window) else {
                return;
            };
            let view = self.browse.path_view(cx);
            let _ = window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    if view.claims(&answer) {
                        view.receive(answer, window, cx);
                    }
                })
            });
            return;
        }
        let path = document
            .get("path")
            .and_then(Json::as_str)
            .unwrap_or_default();
        let failed = document.get("failed").and_then(Json::as_bool) == Some(true);
        let mode = number(document, "mode")
            .and_then(|mode| u32::try_from(mode).ok())
            .unwrap_or(0);
        // A pasted file is only shown where it lies, so no request reads it as an answer.
        let answers = !self.browse.route.pasted;
        let answer = route::peeked(
            &self.browse.route.asked,
            path,
            failed,
            mode,
            answers && logic::saving(&self.req),
            answers && logic::folder_mode(&self.req),
        );
        if answer == Peeked::Stale {
            return;
        }
        if self.browse.route.pasted && self.paste_blocked(cx) {
            self.drop_paste(cx);
            return cx.notify();
        }
        self.browse.route.asked.clear();
        let pasted = std::mem::take(&mut self.browse.route.pasted);
        match answer {
            Peeked::Stale => {}
            Peeked::OpenFolder(path) => self.host(cx).open_folder(path),
            // A file where a folder answers is the backend's own refusal, said through the mark's answer.
            Peeked::ProbeMark(path) => self.accept_mark(&path, true, false),
            Peeked::LocateFile { parent, leaf } => {
                // A typed line left the search and the filter when it was sent; a pasted one leaves them once it names a file.
                // The paste itself leaves them, so it keeps its hold on the keys until its row is found.
                if pasted {
                    self.search_exit(cx);
                }
                let route = &mut self.browse.route;
                route.pasted = pasted;
                route.leaf = leaf.clone();
                route.leaf_parent = parent.clone();
                route.leaf_index = -1;
                if pasted {
                    self.find_escape(cx);
                    self.browse.route.select_only = true;
                }
                if parent != self.listing.location
                    || self.browse.refresh_after_route
                    || self.browse.rows_stale()
                {
                    self.host(cx).open_folder(parent);
                } else if self.listing.failed {
                    self.browse.route.leaf.clear();
                    self.browse.route.pasted = false;
                } else if self.browse.in_flight == 0 {
                    self.host(cx).locate_file(leaf);
                }
            }
            Peeked::Say(..) if pasted => cx.notify(),
            Peeked::Say(said, loud) => self.host(cx).say_route(said, loud),
        }
    }

    pub(super) fn located(&mut self, document: &Json, cx: &mut Context<Self>) {
        let directory = document
            .get("directory")
            .and_then(Json::as_str)
            .unwrap_or_default();
        let path = document
            .get("path")
            .and_then(Json::as_str)
            .unwrap_or_default();
        let index = number(document, "index").unwrap_or(-1);
        if let Some(refresh) = &self.browse.refresh
            && (refresh.listing.is_pending()
                || number(document, "listing")
                    .is_some_and(|stamp| refresh.stamp != Some(stamp as usize)))
        {
            return;
        }
        let route = &self.browse.route;
        match route::located(&route.leaf, &route.leaf_parent, directory, path, index) {
            Located::Stale => {}
            Located::Filtered(name) => {
                self.browse.route.leaf.clear();

                self.browse.route.leaf_index = -1;
                let silent = std::mem::take(&mut self.browse.route.select_only);
                if std::mem::take(&mut self.browse.route.pasted) {
                    // A folder request lists no files, so there the missing row is no news.
                    if !logic::folder_mode(&self.req) {
                        self.host(cx).say_route(Said::Filtered(name), false);
                    }
                } else if !silent {
                    self.host(cx).say_route(Said::Filtered(name), true);
                }
            }
            Located::Row(row) => {
                self.browse.route.leaf_index = row as i64;
                if let Some(refresh) = &mut self.browse.refresh {
                    refresh.anchor_row = Some(row);
                    refresh.resolved = None;
                    self.browse.route.leaf.clear();
                    self.browse.route.leaf_index = -1;
                    self.browse.route.select_only = false;
                    return;
                }
                self.place_cursor(row, true, cx);
                self.take_leaf(cx);
            }
        }
    }

    // What the shared path entry asks: a committed folder or file is peeked first, Tab's peek goes to the child.
    pub(super) fn path_out(&mut self, out: Out, cx: &mut Context<Self>) {
        if self.answered() {
            return;
        }
        match out {
            // PathBar.js hands a typed smb:// line back untouched, and the chooser peeks it as it peeks a path.
            Out::Open { path, .. } | Out::Network(path) => {
                let interrupted_refresh = self.browse.refresh.take().is_some();
                self.browse.refresh_target = RefreshTarget::Ready;
                self.drop_paste(cx);
                self.search_exit(cx);
                self.browse.route.asked = path.clone();
                self.find_escape(cx);
                let view = self.browse.path_view(cx);
                self.chrome.restore = Some(view.read(cx).focus.clone());
                self.chrome.restore_path = Some(view.read(cx).entry.text.clone());
                self.chrome.reopen_path = false;
                self.browse.route.select_only = false;
                self.browse.route.leaf.clear();
                if interrupted_refresh {
                    self.browse.in_flight = 0;
                    self.browse.reply_gen = 0;
                    self.browse
                        .listing
                        .update(cx, |view, _| view.listing_mut().cancel());
                    self.browse.refresh_after_route = true;
                    self.sync_facts(cx);
                }
                self.send_listing(&crate::path::peek_line(&path, 0, self.show_hidden()));
            }
            Out::Send { line, .. } => {
                self.send_listing(&line);
            }
            Out::Said(text) => self.say(text, false, cx),
            Out::Closed => {
                self.drop_paste(cx);
                self.browse.route.asked.clear();
                if self.browse.refresh.is_none() {
                    self.browse.route.leaf.clear();
                }
                self.finish_route_refresh(cx);
                self.browse.focus_filename = self.browse.filename.is_some();
                cx.notify();
            }
            Out::ReadHistory => self.read_jump_history(cx),
            Out::Editing => self.cancel_refresh_return(),
            Out::Focus(_) => {}
        }
    }
}
