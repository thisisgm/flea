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
        self.set_scroll(y);
        self.surface.reveal_after_layout = None;
    }

    pub(crate) fn set_scroll(&mut self, y: f32) {
        let y = y.max(0.);
        if self.scroll_y != y {
            self.scroll_revision = self.scroll_revision.wrapping_add(1);
        }
        self.scroll_y = y;
        self.surface.grid.scroll = y;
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
        let content = if self.surface.mode == "list" {
            self.drawn_total() as f32 * self.state.borrow().file_metrics().row
        } else {
            self.grid_view()
                .layout(Shown::All(self.drawn_total()))
                .extent()
        };
        Some((
            View {
                bounds,
                content_w: f64::from(f32::from(bounds.size.width)),
                content_h: f64::from(content),
                sideways: false,
            },
            (0., f64::from(self.scroll_y)),
        ))
    }

    // A knob drag or lane press moves the body and asks for the rows it now shows, as the wheel does.
    fn position(&mut self, position: (f64, f64), cx: &mut Context<Self>) {
        let line = if self.surface.mode == "list" {
            self.set_scroll_y(position.1 as f32);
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
