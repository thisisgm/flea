//! The focused Dual pane uses its column header when the cursor is outside the visible rows.
use super::{composition::Geometry, startup::View};
use crate::{
    list::{Metrics, Palette},
    state::Shell,
};
use gpui::{div, px, App, Div, Styled, Window};

impl Shell {
    pub(super) fn dual_edge(
        &self,
        geometry: &Geometry,
        palette: Palette,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        if self.view != View::Dual
            || !self.file_pane_focused(self.focus_side, window, cx)
            || cx.has_active_drag()
            || self.slots.covers.get(self.focus_side)?.is_some()
            || self.flash_covers(self.focus_side)
        {
            return None;
        }
        let host = self.panes.get(self.focus_side)?.as_ref()?;
        let pane = &host.pane;
        let grow = self.grows[self.focus_side];
        let total = host.filter.shown_total(pane.held.total);
        let row = host.list.borrow().file_metrics().row;
        let (first, end) = grow.span(
            host.input.drawn(pane.scroll_y),
            pane.viewport_height(),
            row,
            total,
        );
        let shown = host.filter.shown.as_deref();
        let cursor_visible =
            (first..end).any(|at| shown.map_or(at, |rows| rows[at]) == pane.cursor);
        if host.drawn_list && cursor_visible {
            return None;
        }
        let pane = geometry.panes.get(self.focus_side)?;
        let header = Metrics::for_typeface(&self.active_typeface()).header;
        // The row painter owns the edge below the column header.
        let height = header.min((pane.height - header).max(0.));
        (height > 0. && pane.width > 0.).then(|| {
            div()
                .absolute()
                .left(px(pane.x))
                .top(px(pane.y + header))
                .w(px(pane.width.min(crate::controls::EDGE)))
                .h(px(height))
                .bg(palette.controls.focus)
        })
    }
}
