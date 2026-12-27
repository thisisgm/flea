//! "/" in the chooser: the main window's Filter040 line over the chooser's listing, its strip under the column titles (picker-filter board).
use super::picker::Picker;
use super::refresh::RefreshTarget;
use crate::g2::listing_filter::{
    filter::{Asked, Filter, PaneSeam},
    present,
    strip::StripState,
    wire::{self, Line},
};
use crate::g2::picker_listing::view::ListingView;
use crate::list::Typeface;
use gpui::{prelude::*, AnyView, AppContext, Context, Entity, WeakEntity, Window};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindReturn {
    Answer(u64),
    Refresh(super::find_input::MatchReturn),
}

pub struct Find {
    pub owner: Filter,
    pub(super) strip: Rc<RefCell<StripState>>,
    view: Option<Entity<QueryView>>,
    pub(super) entry: crate::path::entry::Entry,
    pub(super) drawn: RefCell<super::text::Drawn>,
    kept: Option<(usize, Rc<[usize]>, String)>,
    // The backend's listing stamp on the rows in force, the numbering every answer must name.
    pub(super) stamp: Option<usize>,
    pub(super) enter_after: Option<FindReturn>,
    pub(super) enter_window: Option<(usize, usize)>,
    pub(super) edit_scroll_revision: u64,
}

struct QueryView {
    picker: WeakEntity<Picker>,
    strip: Rc<RefCell<StripState>>,
}

impl gpui::Render for QueryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        if cx.try_global::<crate::presentation::Fonts>().is_some() {
            self.strip.borrow_mut().typeface = Typeface::for_window(window, cx);
        }
        gpui::div()
            .flex_none()
            .w_full()
            .h(gpui::px(self.strip.borrow().height()))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    if view
                        .strip
                        .borrow()
                        .laid
                        .is_some_and(|laid| laid.way_out.contains(&event.position))
                    {
                        let _ = view.picker.update(cx, |picker, cx| {
                            window.focus(&picker.focus, cx);
                            picker.find_escape(cx);
                        });
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|view, event: &gpui::MouseDownEvent, window, cx| {
                    let opened = view.picker.update(cx, |picker, cx| {
                        let inside = picker
                            .find
                            .drawn
                            .borrow()
                            .bounds
                            .is_some_and(|bounds| bounds.contains(&event.position));
                        inside && picker.open_query_menu(event.position, window, cx)
                    });
                    if opened.unwrap_or(false) {
                        cx.stop_propagation();
                    }
                }),
            )
            .children(self.picker.upgrade().map(|picker| {
                super::text::Input::new(picker, self.strip.borrow().typeface.clone())
                    .strip(self.strip.clone())
            }))
    }
}

impl Find {
    pub fn new(typeface: Typeface) -> Self {
        let mut strip = StripState::new(typeface);
        strip.external_query = true;
        Self {
            owner: Filter::default(),
            strip: Rc::new(RefCell::new(strip)),
            view: None,
            entry: Default::default(),
            drawn: RefCell::default(),
            kept: None,
            stamp: None,
            enter_after: None,
            enter_window: None,
            edit_scroll_revision: 0,
        }
    }

    // FilterStrip's way out shows in the footer too while a query stands.
    pub fn holds_query(&self) -> bool {
        !self.owner.query().is_empty()
    }
}

// The chooser's listing behind the filter: its cursor and scroll; a chooser holds no marks for the filter to prune.
struct Seam<'a> {
    view: &'a mut ListingView,
    stamp: usize,
    moved: &'a mut bool,
    selected: &'a [usize],
    marks: &'a mut Vec<usize>,
    unmarked: &'a mut bool,
}

impl PaneSeam for Seam<'_> {
    fn listing(&self) -> usize {
        self.stamp
    }
    fn total(&self) -> usize {
        self.view.listing().total()
    }
    fn cursor(&self) -> Option<usize> {
        (self.total() > 0).then(|| self.view.listing().cursor())
    }
    fn set_cursor(&mut self, row: usize) {
        self.view.listing_mut().move_cursor(row);
        *self.moved = true;
    }
    fn show_view(&mut self, _: usize) {
        *self.moved = true;
    }
    fn selected(&self) -> Vec<usize> {
        self.selected.to_vec()
    }
    fn unmark(&mut self, rows: &[usize]) {
        *self.unmarked |= !rows.is_empty();
    }
    fn mark(&mut self, rows: &[usize]) {
        self.marks.extend_from_slice(rows);
    }
    fn focus_list(&mut self) {}
    fn refill(&mut self) {
        *self.moved = true;
    }
}

impl Picker {
    // One change to the filter: its request goes out, the cursor's window is asked, then the rows and strip follow.
    pub(super) fn find_update(
        &mut self,
        change: impl FnOnce(&mut Filter, &mut dyn PaneSeam) -> Option<Asked>,
        cx: &mut Context<Self>,
    ) -> bool {
        let stamp = self.find.stamp.unwrap_or(usize::MAX);
        let mut moved = false;
        let visible_rank = self.refresh_filter_visible_rank(cx);
        let had_query = self.find.holds_query();
        let selected = self.browse.listing.read(cx).selected_indices();
        let mut marks = Vec::new();
        let mut unmarked = false;
        let owner = &mut self.find.owner;
        let asked = self.browse.listing.update(cx, |view, _| {
            change(
                owner,
                &mut Seam {
                    view,
                    stamp,
                    moved: &mut moved,
                    selected: &selected,
                    marks: &mut marks,
                    unmarked: &mut unmarked,
                },
            )
        });
        if let Some(asked) = asked {
            let recovering = self.retry_stale_listing(cx);
            if self.find_refresh_stamp().is_some() {
                self.find_ask_refresh();
            } else if !recovering {
                self.send_listing(wire::request(asked.id, &asked.query).trim_end());
            }
        }
        if !self.find.owner.typing() {
            self.find.entry.close();
        }
        let previous = self.listing.cursor;
        let cleared = had_query && !self.find.holds_query();
        if cleared {
            self.cancel_refresh_return();
        }
        self.find_refresh(cx);
        let cursor = self.browse.listing.read(cx).listing().cursor();
        if self.browse.refresh.is_some() {
            self.refresh_filter_feedback(previous, cursor, visible_rank, cleared, cx);
        } else if moved || cleared {
            self.browse.refresh_target = RefreshTarget::Ready;
            self.place_cursor(cursor, true, cx);
        }
        if !marks.is_empty() {
            self.select_indices(marks, cx);
        }
        if unmarked {
            self.prune_filtered_marks(cx);
        }
        if cleared {
            self.retry_stale_listing(cx);
            self.finish_refresh(cx);
        }
        cx.notify();
        unmarked
    }

    // The drawn rows, the query's run and the strip, all from the answer in force.
    pub(super) fn find_refresh(&mut self, cx: &mut Context<Self>) {
        let stamp = self.find.stamp.unwrap_or(usize::MAX);
        let owner = &self.find.owner;
        if let Some(drawn) = owner.drawn(stamp) {
            self.find.kept = Some((stamp, Rc::from(drawn.rows()), drawn.query.clone()));
        } else if owner.asked().is_none()
            || !self.find.kept.as_ref().is_some_and(|held| held.0 == stamp)
        {
            self.find.kept = None;
        }
        let shown = self.find.kept.as_ref().map(|held| held.1.clone());
        let strip = if owner.up() {
            let folder = std::path::Path::new(&self.listing.location)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("/");
            let mut text = present::strip(owner, stamp, folder, &self.locale.catalog);
            if owner.asked().is_some() && owner.drawn(stamp).is_none() && self.find.kept.is_some() {
                text.summary = self.find.strip.borrow().text.summary.clone();
            }
            if owner.typing() {
                text.query = self.find.entry.text.clone().into();
            }
            self.find.strip.borrow_mut().text = text;
            let state = Rc::clone(&self.find.strip);
            let picker = cx.entity().downgrade();
            let view = self
                .find
                .view
                .get_or_insert_with(|| {
                    cx.new(|_| QueryView {
                        picker,
                        strip: state,
                    })
                })
                .clone();
            view.update(cx, |_, cx| cx.notify());
            Some(AnyView::from(view))
        } else {
            None
        };
        let query = self
            .find
            .kept
            .as_ref()
            .map_or_else(String::new, |held| held.2.clone());
        self.browse.listing.update(cx, |view, cx| {
            view.set_filtered(shown, &query, strip);
            cx.notify();
        });
        self.sync_facts(cx);
    }

    // Escape clears a standing filter first; false when no filter is up, so the chooser's own Escape runs.
    pub(super) fn find_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.find.owner.up() {
            return false;
        }
        self.popup_menu.close();
        self.cancel_refresh_return();
        self.find_update(
            |filter, pane| {
                filter.escape(pane);
                None
            },
            cx,
        );
        true
    }

    // A `filtered` line: the answer in force lands whole, a stale one is dropped, a broken one is said and never used.
    pub(super) fn find_line(&mut self, line: &str, cx: &mut Context<Self>) {
        match wire::read(line, self.find.owner.oldest()) {
            Ok(Line::Answer(answer)) => {
                let id = answer.id;
                let staged = self.find_refresh_stamp();
                let ahead = self
                    .find
                    .owner
                    .asked()
                    .is_some_and(|asked| asked.id == id && Some(asked.listing) == staged);
                let cursor = self.listing.cursor;
                let mut landed = false;
                let pruned = self.find_update(
                    |filter, pane| {
                        landed = filter.receive(answer, pane).is_ok();
                        None
                    },
                    cx,
                );
                if let Some(stamp) = staged.filter(|_| ahead) {
                    if !landed && let Some(asked) = self.find.owner.retry_ahead(stamp) {
                        self.send_listing(wire::request(asked.id, &asked.query).trim_end());
                    }
                    self.finish_refresh(cx);
                    return;
                }
                if landed && !pruned {
                    self.prune_filtered_marks(cx);
                }
                if landed && self.listing.cursor == cursor && self.browse.refresh.is_none() {
                    self.refill_viewport(cx);
                }
                if landed && self.find.enter_after == Some(FindReturn::Answer(id)) {
                    self.cancel_refresh_return();
                    self.find_enter(true, cx);
                }
                self.finish_refresh(cx);
            }
            Ok(Line::Stale) => self.finish_refresh(cx),
            Ok(Line::Other) => {}
            Err(detail) => {
                let text = self
                    .locale
                    .catalog
                    .tr_args("window.backend_protocol", &[&detail]);
                self.say(text, true, cx);
                if self.browse.refresh.is_some() {
                    self.fail_listing(crate::g2::picker_listing::Cause::Protocol, cx);
                }
            }
        }
    }

    pub(super) fn find_refresh_stamp(&self) -> Option<usize> {
        self.browse
            .refresh
            .as_ref()
            .and_then(|refresh| refresh.stamp)
    }

    pub(super) fn find_ask_refresh(&mut self) {
        if let Some(stamp) = self.find_refresh_stamp()
            && let Some(asked) = self.find.owner.ask_ahead(stamp)
        {
            self.send_listing(wire::request(asked.id, &asked.query).trim_end());
        }
    }

    // Rows under a new stamp: a re-read or sort of this folder asks the standing query again.
    pub(super) fn find_stamp(&mut self, stamp: usize, cx: &mut Context<Self>) {
        if self.find.stamp == Some(stamp) {
            return;
        }
        self.find.stamp = Some(stamp);
        if self.find.owner.up() {
            self.find_update(|filter, pane| filter.renumbered(pane), cx);
        }
    }

    // A new folder drops the filter, as the main window's does.
    pub(super) fn find_abandon(&mut self, cx: &mut Context<Self>) {
        self.popup_menu.close();
        self.find.entry.close();
        self.cancel_refresh_return();
        self.find.kept = None;
        let stamp = self.find.stamp.take().unwrap_or(usize::MAX);
        if !self.find.owner.up() {
            return;
        }
        // The old folder's cursor window is never asked: the new folder's list request follows.
        let (owner, mut moved) = (&mut self.find.owner, false);
        let mut marks = Vec::new();
        let mut unmarked = false;
        self.browse.listing.update(cx, |view, _| {
            owner.abandon(&mut Seam {
                view,
                stamp,
                moved: &mut moved,
                selected: &[],
                marks: &mut marks,
                unmarked: &mut unmarked,
            })
        });
        self.find_refresh(cx);
    }
}
