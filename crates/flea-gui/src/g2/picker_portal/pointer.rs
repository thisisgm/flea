//! The chooser's location press, grid wheel and row clicks keep the existing entry, zoom policy and activation contract.
use super::Picker;
use crate::grid::ZoomInput;
use crate::input::{scroll, wheel_delivery};
use flea::ui_logic_picker_portal::{self as logic, DoubleAction};
use gpui::{Context, MouseButton, MouseDownEvent, ScrollDelta, ScrollEvent, TouchPhase, Window};

impl Picker {
    fn pointer_blocked(&self) -> bool {
        self.pointer_owner_blocked() || !self.browse.route.asked.is_empty()
    }

    pub(super) fn listing_input_blocked(&self) -> bool {
        self.pointer_blocked()
            || self.chrome.menu_view.is_some()
            || self.popup_menu.opened()
            || self.listing.failed
            || self.listing.state == "loading"
    }

    fn pointer_owner_blocked(&self) -> bool {
        self.answered()
            || self.backend_unavailable()
            || self.accept_state().submitting()
            || self.folder_busy()
            || self.chrome.menu.is_some()
    }

    // Single-click mode suppresses repeat taps on one row but activates a different row; double-click mode requires the same target twice.
    fn row_activates(&self, clicks: usize, first_path: &str, path: &str) -> bool {
        if self.preferences.followed.single_click {
            clicks == 1 || !logic::same_tap(first_path, path)
        } else {
            clicks == 2 && logic::same_tap(first_path, path)
        }
    }

    pub(super) fn a11y_click_row(
        &mut self,
        target: &crate::accessibility::listing::ListingRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let refreshing = self.browse.refresh.is_some();
        if self.pointer_blocked()
            || self.chrome.menu_view.is_some()
            || self.popup_menu.opened()
            || self.listing.failed
            || !refreshing && self.listing.state != "ready"
        {
            return;
        }
        let view = self.browse.listing.read(cx);
        let held = view.listing().held();
        if held.listing != target.listing
            || !flea::ui_logic_listing_filter::cursor_shown(view.shown(), Some(target.index))
            || !self.search.operable(&held, target.index)
        {
            return;
        }
        let Some(row) = held.row(target.index).filter(|row| row.name == target.name) else {
            return;
        };
        let directory = flea::ui_logic_picker_listing::directory(row.dir, row.mode, &row.icon);
        let path = view.listing().row_path(&row.name);
        window.focus(&self.focus, cx);
        self.end_range();
        if refreshing {
            self.move_cursor(target.index, cx);
            return;
        }
        self.select_drawn_row(target.index, cx);
        if logic::saving(&self.req) {
            self.activate_row(target.index, cx);
        } else {
            match self.double_activate(Some(directory), &path, &path, cx) {
                DoubleAction::Open => self.open_folder(&path, cx),
                DoubleAction::Mark => self.toggle_mark(target.index, cx),
                _ => {}
            }
        }
        cx.notify();
    }

    pub(super) fn row_pointer(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let refreshing = self.browse.refresh.is_some();
        if self.backend_unavailable()
            || self.answered()
            || self.accept_state().submitting()
            || self.listing.failed
            || (!refreshing && self.listing.state != "ready")
            || self.chrome.menu_view.is_some()
        {
            return;
        }
        if !refreshing && self.header_press(event, cx) {
            return;
        }
        let hit = self
            .browse
            .listing
            .update(cx, |view, _| view.pointer_hit(event.position));
        let Some(hit) = hit else { return };
        let held = self.browse.listing.read(cx).listing().held();
        if !self.search.operable(&held, hit.index) {
            return;
        }
        if self.search.owner.typing() {
            self.search_update(
                None,
                crate::g2::file_search::Search::commit_result_press,
                cx,
            );
        }
        if self.find.owner.typing() {
            self.find_update(
                |filter, pane| {
                    filter.commit(pane);
                    None
                },
                cx,
            );
        }
        if refreshing {
            self.end_range();
            self.move_cursor(hit.index, cx);
            return;
        }
        if event.modifiers.shift && self.marks_allowed() {
            self.extend_to(hit.index, cx);
            return;
        }
        self.end_range();
        self.select_drawn_row(hit.index, cx);
        if hit.checkbox {
            self.toggle_mark(hit.index, cx);
        } else if logic::saving(&self.req) && !hit.directory {
            self.activate_row(hit.index, cx);
            // A row click names Filename but keeps the keyboard on the listing, as v0.3.12 does.
            self.browse.focus_filename = false;
        } else if self.row_activates(event.click_count, &hit.first_path, &hit.path) {
            match self.double_activate(Some(hit.directory), &hit.path, &hit.path, cx) {
                DoubleAction::Open => self.open_folder(&hit.path, cx),
                DoubleAction::Mark => self.toggle_mark(hit.index, cx),
                _ => {}
            }
        }
    }

    pub(super) fn path_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        // The open filter menu's window-wide card sits above and takes this press as its outside click.
        if self.chrome.menu_view.is_some() {
            return;
        }
        if self.pointer_blocked() {
            cx.stop_propagation();
            return;
        }
        let path = self.browse.path_view(cx);
        if path.read(cx).editing() {
            return;
        }
        // A parent crumb opens its folder, as the main window's strip does (issue 354); every other press opens the entry.
        if let crate::path::strip::Tap::Open(folder) =
            path.update(cx, |path, _| path.tap_at(0, event))
        {
            window.focus(&self.focus, cx);
            self.open_folder(&folder, cx);
            cx.stop_propagation();
            return;
        }
        self.browse.window = Some(window.window_handle());
        path.update(cx, |path, cx| path.open(window, cx));
        cx.stop_propagation();
    }

    pub(super) fn side_button(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every press reaches this capture first, and any of them outranks a paste still being checked.
        self.drop_paste(cx);
        if !matches!(event.button, MouseButton::Navigate(_)) {
            return;
        }
        let Some(binding) = crate::window::input::pointer("window", "any", event) else {
            return;
        };
        if !matches!(binding.effect, "backOrParent" | "forward") {
            return;
        }
        // A history press belongs to the chooser, including while another input owner refuses it.
        cx.stop_propagation();
        if self.pointer_owner_blocked()
            || self.accept_state().collision_review()
            || self.browse.path_view(cx).read(cx).holds_keyboard(window)
            || (binding.effect == "forward"
                && (self.browse.listing.read(cx).listing().is_pending()
                    || !self.browse.route.asked.is_empty()))
        {
            return;
        }
        match binding.effect {
            "backOrParent" if !self.can_go_back() => self.go_up(cx),
            "backOrParent" => self.go_back(cx),
            "forward" => self.go_forward(cx),
            _ => unreachable!(),
        }
    }

    pub(super) fn listing_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if self.pointer_blocked() || event.touch_phase == TouchPhase::Cancelled {
            return;
        }
        let view = self.browse.listing.read(cx);
        if view.listing().is_pending() && self.browse.refresh.is_none() {
            return;
        }
        if view.view_mode() == "list" {
            return self.list_wheel(event, cx);
        }
        let state = view.grid_state();
        let state = state.borrow();
        if state.layout.is_none() || !state.bounds.contains(&event.position) {
            return;
        }
        let bounds = state.bounds;
        drop(state);
        let zooming = event.modifiers.control && self.preferences.followed.ctrl_zoom;
        if zooming && view.listing().is_pending() {
            return;
        }
        let Some(delivery) = wheel_delivery(event, true, f64::from(bounds.size.height)) else {
            return;
        };
        if delivery.pixel == 0. && delivery.angle == 0. {
            return;
        }
        let input = ZoomInput {
            touchpad: scroll::is_touchpad(delivery.phase),
            pixels: delivery.pixel as f32,
            angle: delivery.angle as f32,
        };
        let before_zoom = zooming.then(|| view.visible_range());
        let next = self.browse.listing.update(cx, |view, cx| {
            let next = if zooming {
                view.zoom_grid(input)
            } else {
                let delta = match event.delta {
                    ScrollDelta::Pixels(_) => scroll::touch_distance(delivery.pixel) as f32,
                    _ => f32::from(scroll::wheel_delta(&event.delta, bounds.size).y),
                };
                let grid = view.grid_view();
                let shown = view.shown().map_or(
                    crate::grid::Shown::All(view.listing().total()),
                    crate::grid::Shown::Only,
                );
                view.set_scroll_y(grid.layout(shown).clamp(view.scroll_y() - delta));
                None
            };
            if !zooming || next.is_some() {
                cx.notify();
            }
            next
        });
        if let Some(size) = next {
            self.persist_thumbnail(size, cx);
        }
        if !zooming || next.is_some() {
            let view = self.browse.listing.read(cx);
            let refill = before_zoom.is_none_or(|before| {
                if view.shown().is_some() {
                    view.newly_visible_matches_missing(&before)
                } else {
                    view.visible_window_request().is_some()
                }
            });
            if !self.retry_stale_listing(cx) && refill {
                self.refill_grid(cx);
            }
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn list_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let bounds = self.browse.listing.read(cx).drawn().drawn.bounds;
        let Some(delivery) = wheel_delivery(event, true, f64::from(bounds.size.height)) else {
            return;
        };
        if !bounds.contains(&event.position) || (delivery.pixel == 0. && delivery.angle == 0.) {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Pixels(_) => scroll::touch_distance(delivery.pixel) as f32,
            _ => f32::from(scroll::wheel_delta(&event.delta, bounds.size).y),
        };
        let ask = self.browse.listing.update(cx, |view, cx| {
            view.list_scroll_by(delta);
            cx.notify();
            view.list_window_request()
        });
        if !self.retry_stale_listing(cx)
            && let Some(line) = ask
        {
            self.send_listing(&line);
        }
        cx.notify();
        cx.stop_propagation();
    }

    pub(super) fn refill_viewport(&self, cx: &mut Context<Self>) {
        if !self.browse.rows_stale()
            && !self.answered()
            && !self.backend_unavailable()
            && let Some(line) = self.browse.listing.read(cx).visible_window_request()
        {
            self.send_listing(&self.listing_request(line, cx));
        }
    }

    pub(super) fn refill_grid(&self, cx: &mut Context<Self>) {
        // Rows are data, not input: a menu or pending request never holds back the rows a grid draws.
        if self.browse.rows_stale() || self.answered() || self.backend_unavailable() {
            return;
        }
        if let Some(line) = self.browse.listing.read(cx).grid_window_request() {
            self.send_listing(&line);
        }
    }
}
