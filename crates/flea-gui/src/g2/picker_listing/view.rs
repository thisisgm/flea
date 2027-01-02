//! The listing and Save entities draw through the G1.06 Element.
use super::listing::{Cause, Listing};
use super::save::SaveField;
use crate::list::header::HeaderElement;
use crate::list::{Density, ListState, Typeface};
use flea::i18n::I18n;
use gpui::{div, prelude::*, AnyView, Context, IntoElement, Render, Window};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub struct ListingView {
    listing: Listing,
    pub(super) surface: super::surface::Surface,
    pub(super) i18n: Arc<I18n>,
    pub(super) state: Rc<RefCell<ListState>>,
    pub(super) scroll_y: f32,
    pub(super) scroll_user: bool,
    pub(super) scroll_revision: u64,
    // The name filter's drawn rows, None while every row is drawn, and its strip under the column titles.
    pub(super) shown: Option<Rc<[usize]>>,
    pub(super) cursor_rank: std::cell::Cell<Option<(usize, Option<usize>)>>,
    strip: Option<AnyView>,
    pub(super) search: super::search::Presentation,
    pub(super) last_tap: String,
    pub(super) picture_policy: crate::grid::element::pictures::Policy,
    pub(super) bars: crate::g2::quick_look_overlay::scroller::overlay::Overlay,
    pub(crate) name_tips_blocked: bool,
    pub(crate) name_tip: crate::name_tip::Owner,
    highlight_today: bool,
    midnight: Option<gpui::Task<()>>,
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

impl ListingView {
    pub(crate) fn set_listing_focus(&mut self, focused: bool, query_typing: bool, blocked: bool) {
        self.set_focused(focused);
        self.surface.query_typing = query_typing;
        self.name_tips_blocked = blocked;
    }
    pub(crate) fn name_tip_state(&self) -> &Rc<RefCell<ListState>> {
        &self.state
    }
    pub fn apply_settings(&mut self, data: &flea::jsondoc::Json, cx: &mut Context<Self>) -> bool {
        let changed = self.listing.apply_settings(data);
        self.picture_policy = crate::grid::element::pictures::Policy::read(data);
        self.state.borrow_mut().view.order = self.listing.order();
        self.state.borrow_mut().view.set_lang_marks(
            data.get("langMarks").and_then(flea::jsondoc::Json::as_bool) != Some(false),
        );
        // Highlight today's dates marks the chooser's rows as v0.3.12's shared Row.qml did.
        self.highlight_today = data
            .get("highlightToday")
            .and_then(flea::jsondoc::Json::as_bool)
            == Some(true);
        self.sync_today(now_secs(), cx);
        cx.notify();
        changed
    }

    pub(crate) fn set_modified_time(&mut self, show: bool, cx: &mut Context<Self>) -> bool {
        let mut state = self.state.borrow_mut();
        if state.view.picker_modified_time == show {
            return false;
        }
        state.view.picker_modified_time = show;
        state.invalidate_text();
        cx.notify();
        true
    }

    pub(crate) fn sync_today(&mut self, now: i64, cx: &mut Context<Self>) {
        // A midnight under 23 h old (the shortest local day) is still today's; past that re-read it.
        const SHORTEST_DAY_SECS: i64 = 23 * 3600;
        if !self.highlight_today {
            self.state.borrow_mut().view.today = None;
            self.midnight = None;
            return;
        }
        let mut state = self.state.borrow_mut();
        state.view.today = Some(match state.view.today {
            Some(start) if now >= start && now - start < SHORTEST_DAY_SECS => start,
            _ => crate::row::format::day_start(now),
        });
        drop(state);
        if self.midnight.is_some() {
            return;
        }
        let wait = crate::row::format::seconds_until_midnight(now).max(0) as u64 + 1;
        self.midnight = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(wait))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.midnight = None;
                view.sync_today(now_secs(), cx);
                cx.notify();
            });
        }));
    }

    #[cfg(test)]
    pub(crate) fn has_midnight_wake(&self) -> bool {
        self.midnight.is_some()
    }

    #[cfg(test)]
    pub(crate) fn drawn_marks(&self) -> Vec<crate::row::marks::Mark> {
        self.state
            .borrow()
            .visible()
            .iter()
            .filter_map(|row| row.prepared.as_ref().map(|row| row.mark))
            .collect()
    }

    pub fn new(i18n: I18n, typeface: Typeface) -> Self {
        let mut state = ListState::new(typeface);
        state.density = Density::Normal;
        let mut view = Self {
            listing: Listing::default(),
            surface: Default::default(),
            i18n: Arc::new(i18n),
            state: Rc::new(RefCell::new(state)),
            scroll_y: 0.,
            scroll_user: false,
            scroll_revision: 0,
            shown: None,
            cursor_rank: Default::default(),
            strip: None,
            search: Default::default(),
            last_tap: String::new(),
            picture_policy: crate::grid::element::pictures::Policy::read(
                &flea::jsondoc::Json::Null,
            ),
            bars: Default::default(),
            name_tips_blocked: false,
            name_tip: Default::default(),
            highlight_today: false,
            midnight: None,
        };
        view.sync_catalog();
        view
    }

    /// The rows a standing name filter draws and its query, whose run each drawn name marks.
    pub fn set_filtered(
        &mut self,
        shown: Option<Rc<[usize]>>,
        query: &str,
        strip: Option<AnyView>,
    ) {
        self.state
            .borrow_mut()
            .view
            .set_query(if shown.is_some() { query } else { "" });
        self.search.filter_empty = (!query.is_empty()
            && shown.as_ref().is_some_and(|rows| rows.is_empty()))
        .then(|| query.to_owned());
        if match (&self.shown, &shown) {
            (Some(old), Some(new)) => !Rc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        } {
            self.cursor_rank.set(None);
        }
        if self.shown.is_some() && shown.is_none() {
            self.surface.filter_cleared = Some(self.generation());
        } else if shown.is_some() {
            self.surface.filter_cleared = None;
        }
        self.shown = shown;
        if self.strip.is_some() != strip.is_some() {
            self.surface.refill_after_layout = Some(self.generation());
        }
        self.strip = strip;
    }

    pub fn shown(&self) -> Option<&[usize]> {
        self.shown.as_deref()
    }

    pub fn open(&mut self, path: &str) {
        self.set_scroll(0.);
        self.surface.reveal_after_layout = None;
        self.listing.open(path);
        self.state.borrow_mut().view.order = self.listing.order();
    }

    pub fn generation(&self) -> u64 {
        self.listing.generation()
    }

    pub fn receive(&mut self, generation: u64, line: &str) -> bool {
        self.listing.receive(generation, line)
    }

    pub fn fail(&mut self, generation: u64, cause: Cause) -> bool {
        self.listing.fail(generation, cause)
    }

    pub fn facts(&self) -> super::listing::Facts {
        let mut facts = self.listing.facts();
        if self.drawn_cursor_rank().is_none() {
            facts.cursor_file = None;
        }
        facts
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    pub fn listing_mut(&mut self) -> &mut Listing {
        &mut self.listing
    }

    // Scrolls the least distance that keeps the cursor row inside the last drawn box.
    pub fn reveal(&mut self) {
        if self.surface.mode == "grid" {
            // The rows that brought this cursor may be the first tagged ones, so the tiles take their height first.
            self.surface.grid.scroll = self.scroll_y;
            self.settle_tags();
            let view = self.grid_view();
            let total = self
                .shown
                .as_ref()
                .map_or(self.listing.total(), |rows| rows.len());
            let layout = view.layout(crate::grid::Shown::All(total));
            self.set_scroll_cursor(
                layout.reveal(self.scroll_y, self.drawn_cursor_rank().unwrap_or(0)),
            );
            return;
        }
        let height = f32::from(self.state.borrow().drawn.bounds.size.height);
        let row_height = self.state.borrow().file_metrics().row;
        let top = self.drawn_cursor_rank().unwrap_or(0) as f32 * row_height;
        self.set_scroll_cursor(self.list_reveal_scroll(top, row_height, height));
    }

    pub(crate) fn drawn(&self) -> std::cell::Ref<'_, ListState> {
        self.state.borrow()
    }

    // Test hooks into what the frame drew.
    #[cfg(test)]
    pub fn shaped_rows(&self) -> u64 {
        self.state.borrow().rows.misses
    }

    #[cfg(test)]
    pub fn painted_cells(&self) -> usize {
        self.state.borrow().painted_cells.get()
    }

    #[cfg(test)]
    pub fn header_frames(&self) -> u64 {
        self.state.borrow().header.drawn.frames
    }
}

impl Render for ListingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cx.try_global::<crate::presentation::Fonts>().is_some() {
            self.state
                .borrow_mut()
                .set_typeface(Typeface::for_window(window, cx));
        }
        crate::g2::plugins::file_icons::register_owner(window, cx.entity_id(), cx);
        crate::g2::plugins::custom_icons::begin_frame(window, cx);
        self.sync_pictures(window, cx);
        self.refill_after_layout(window, cx);
        // A dead backend keeps usable rows; the chooser status already names its failure (EY-479).
        let failure = if self.listing.state() == "dead" && !self.listing.held().rows.is_empty() {
            String::new()
        } else {
            self.listing.failure_line(&self.i18n)
        };
        self.sync_today(now_secs(), cx);
        let body = self.surface_element();
        let contents = self.contents_element(window, cx);
        let empty = self.search_empty(window, cx);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        let ink = palette.foreground;
        let fade =
            (self.view_mode() == "list" && contents.is_none() && empty.is_none()).then(|| {
                let row = self.state.borrow().file_metrics().row;
                let bottom =
                    self.shown().map_or(self.listing.total(), |rows| rows.len()) as f32 * row;
                let state = self.state.clone();
                gpui::canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let scroll = state.borrow().drawn.scroll_y;
                        let foot = scroll + f32::from(bounds.size.height);
                        let height = (foot % row).min(12.).floor();
                        if bottom > foot && height > 0. {
                            let mut strip = bounds;
                            strip.origin.y = bounds.bottom() - gpui::px(height);
                            strip.size.height = gpui::px(height);
                            let base = palette.background;
                            window.paint_layer(|window| {
                                window.paint_quad(gpui::fill(
                                    strip,
                                    gpui::linear_gradient(
                                        180.,
                                        gpui::linear_color_stop(base.opacity(0.), 0.),
                                        gpui::linear_color_stop(base, 1.),
                                    ),
                                ))
                            });
                        }
                    },
                )
                .absolute()
                .inset_0()
            });
        let bars = crate::g2::quick_look_overlay::scroller::overlay::surface(
            cx.entity(),
            ink,
            crate::compositor::corner(cx),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(self.view_mode() == "list", |view| {
                view.child(
                    div()
                        .flex_none()
                        .debug_selector(|| "pk2-header".into())
                        .child(HeaderElement::new(self.state.clone())),
                )
            })
            .children(self.strip.clone())
            .children(self.search.strip.clone())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .debug_selector(|| "pk2-listing".into())
                    .child(body)
                    .children(contents)
                    .children(empty)
                    .children(fade)
                    .child(bars),
            )
            .when(!failure.is_empty(), |view| {
                view.child(div().debug_selector(|| "pk2-failure".into()).child(failure))
            })
            .child(gpui::deferred(crate::name_tip::picker(
                cx.entity(),
                self.name_tip.clone(),
            )))
    }
}

// The Save line: words from SaveField; the view draws.
pub struct SaveView {
    field: SaveField,
    i18n: I18n,
}

impl SaveView {
    pub fn new(i18n: I18n, field: SaveField) -> Self {
        Self { field, i18n }
    }

    pub fn field(&mut self) -> &mut SaveField {
        &mut self.field
    }

    pub fn field_ref(&self) -> &SaveField {
        &self.field
    }
}

impl Render for SaveView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let words = self.field.words(&self.i18n);
        let name = self.field.asked_name().to_owned();
        div()
            .debug_selector(|| "pk2-save-field".into())
            .child(name)
            .when(!words.error.is_empty(), |view| {
                view.child(
                    div()
                        .debug_selector(|| "pk2-save-error".into())
                        .child(words.error),
                )
            })
    }
}
