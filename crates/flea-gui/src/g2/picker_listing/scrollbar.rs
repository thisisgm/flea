//! PickerList and PickerGrid's ViewportScrollBar: the chooser body shares the document views' lane, knob and fade (EY-377).
use super::view::ListingView;
use crate::g2::quick_look_overlay::scroller::{
    overlay::{Overlay, Owner},
    View,
};
use crate::grid::Shown;
use gpui::{Bounds, Context, Pixels};

pub(crate) struct Scrolled(pub Option<String>);
impl gpui::EventEmitter<Scrolled> for ListingView {}

impl ListingView {
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    pub fn scroll_revision(&self) -> u64 {
        self.scroll_revision
    }

    pub fn set_scroll_y(&mut self, y: f32) {
        let y = y.max(0.);
        let moved = self.scroll_y != y;
        if moved {
            self.set_scroll(y);
            self.scroll_revision = self.scroll_revision.wrapping_add(1);
            self.scroll_user = true;
        } else {
            self.scroll_y = y;
            self.surface.grid.scroll = y;
        }
        self.surface.reveal_after_layout = self
            .surface
            .reveal_after_layout
            .and_then(super::refill::SwitchReveal::cancel_reveal);
    }

    pub(crate) fn set_scroll(&mut self, y: f32) {
        self.scroll_user = false;
        let y = y.max(0.);
        self.scroll_y = y;
        self.surface.grid.scroll = y;
    }

    pub(crate) fn set_scroll_cursor(&mut self, y: f32) {
        let y = y.max(0.);
        if self.scroll_y != y {
            self.scroll_user = true;
        }
        self.scroll_y = y;
        self.surface.grid.scroll = y;
    }

    pub(crate) fn list_reveal_scroll(&self, top: f32, row: f32, height: f32) -> f32 {
        let max = (self.drawn_total() as f32 * row - height).max(0.);
        let scroll = if top < self.scroll_y {
            top
        } else if height > 0. && top + row > self.scroll_y + height {
            top + row - height
        } else {
            self.scroll_y
        };
        scroll.clamp(0., max)
    }

    // The rows the body draws: the name filter's when one stands, the whole listing otherwise.
    fn drawn_total(&self) -> usize {
        self.shown().map_or(self.listing().total(), <[usize]>::len)
    }

    #[cfg(test)]
    pub fn bar_shown(&self) -> bool {
        self.bars.vertical_shown()
    }
}

impl Owner for ListingView {
    fn overlay(&mut self) -> &mut Overlay {
        &mut self.bars
    }

    fn viewport(&self, bounds: Bounds<Pixels>) -> Option<(View, (f64, f64))> {
        let (content, scroll) = if self.surface.mode == "list" {
            let state = self.state.borrow();
            (
                self.drawn_total() as f32 * state.file_metrics().row,
                f64::from(state.drawn.scroll_y),
            )
        } else {
            let content = self
                .grid_view()
                .layout(Shown::All(self.drawn_total()))
                .extent();
            (content, f64::from(self.surface.state.borrow().scroll))
        };
        Some((
            View {
                bounds,
                content_w: f64::from(f32::from(bounds.size.width)),
                content_h: f64::from(content),
                sideways: false,
            },
            (0., scroll),
        ))
    }

    fn take_scroll_wake(&mut self) -> bool {
        std::mem::take(&mut self.scroll_user)
    }

    // A knob drag or lane press moves the body and asks for the rows it now shows, as the wheel does.
    fn position(&mut self, position: (f64, f64), cx: &mut Context<Self>) {
        let line = if self.surface.mode == "list" {
            let (height, row) = {
                let state = self.state.borrow();
                (
                    f32::from(state.drawn.bounds.size.height),
                    state.file_metrics().row,
                )
            };
            let mut y = position.1 as f32;
            if height > 0. {
                let max = (self.drawn_total() as f32 * row - height).max(0.);
                y = y.clamp(0., max);
            }
            self.set_scroll_y(y);
            self.list_window_request()
        } else {
            let layout = self.grid_view().layout(Shown::All(self.drawn_total()));
            self.set_scroll_y(layout.clamp(position.1 as f32));
            self.grid_window_request()
        };
        cx.emit(Scrolled(line));
        cx.notify();
    }
}
