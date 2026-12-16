//! Keyboard menus follow the painted row, including filtered positions and grid reflow.
use super::super::lines;
use crate::{list::Metrics, state::Shell, window::composition, window::startup::View};
use flea::ui_logic_context_menus::fit::Rect;
use gpui::Window;

impl Shell {
    pub(super) fn menu_target_rect(
        &self,
        side: usize,
        host: &crate::window::pane::PaneHost,
        row: &flea::protocol::RowFacts,
        pane: composition::Rect,
        window: &Window,
    ) -> Rect {
        let cursor = host.pane.cursor;
        let listing = host.pane.held.listing;
        if self.view == View::Grid {
            if let Some(grid) = &host.grid {
                let state = grid.state.borrow();
                if state
                    .frame_held
                    .as_ref()
                    .is_some_and(|h| h.listing == listing)
                {
                    if let Some(tile) = state.drawn_row(cursor) {
                        return Rect {
                            x: f32::from(state.bounds.left()) + tile.cell.x,
                            y: f32::from(state.bounds.top()) + tile.cell.y,
                            w: tile.cell.width,
                            h: tile.cell.height,
                        };
                    }
                }
            }
        }
        let list = host.list.borrow();
        let drawn = &list.drawn;
        if matches!(self.view, View::List | View::Dual) && drawn.listing == listing {
            if let Some(shown) = list.visible().iter().find(|item| item.index == cursor) {
                let metrics = &drawn.metrics;
                let name = drawn.layout.name;
                let indent = crate::list::outline::indent(row, metrics);
                let width = shown
                    .prepared
                    .as_ref()
                    .map_or(name.width, |prepared| f32::from(prepared.name.line().width));
                return Rect {
                    x: f32::from(drawn.bounds.left()) + metrics.pad + indent,
                    y: f32::from(drawn.bounds.top()) + drawn.grow.top(shown.view, metrics.row)
                        - drawn.scroll_y,
                    w: name.x - metrics.pad + width + metrics.gap,
                    h: metrics.row,
                };
            }
        }
        let face = &list.typeface;
        let metrics = Metrics::for_typeface(face);
        let h = host.pane.row_height();
        let (x, y) = self.columns_cursor_anchor(side).unwrap_or((
            pane.x + metrics.pad,
            pane.y + (cursor as f32 + 0.5) * h - host.pane.scroll_y,
        ));
        let width = lines::shape(crate::row::decorated_name(row), face.body, face, window).width();
        Rect {
            x,
            y: y - h / 2.,
            w: metrics.slot + 2. * metrics.gap + width,
            h,
        }
    }
}
