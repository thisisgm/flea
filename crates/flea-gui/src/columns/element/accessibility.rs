//! Each track exposes only the named rows in its clipped paint snapshot.
use super::*;
use crate::{
    accessibility::{
        listing::{row_node, set_emblem_description, ListingRow},
        set_active_descendant, PaneOwner, Viewport,
    },
    state::Shell,
    window::{navigate::Step, startup::View},
};
use gpui::{A11ySubtreeBuilder, Context};

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;

pub struct TrackTarget {
    slot: Slot,
    path: String,
    position: usize,
    index: usize,
    row: TargetRow,
}

enum TargetRow {
    Listing(ListingRow),
    Peek { name: String, dir: bool },
}

impl TrackElement {
    pub(crate) fn with_accessibility(mut self, owner: PaneOwner, label: String) -> Self {
        self.owner = Some(owner);
        self.accessible_label = Some(label);
        self
    }

    pub(super) fn accessible_rows(
        &self,
        viewport: &mut Viewport<TrackTarget>,
        builder: &mut A11ySubtreeBuilder,
    ) {
        let paint = self.paint.borrow();
        let Some(drawn) = &paint.drawn else {
            return;
        };
        let view = self.view();
        let active = view.slot == Slot::Active;
        let bounds = viewport.bounds;
        for (at, (index, prepared, _)) in paint.visible.iter().enumerate() {
            if prepared.is_none() {
                continue;
            }
            let Some(row) = row_at(&view.rows, self.held.as_deref(), *index) else {
                continue;
            };
            let position = paint.first + at;
            let row_bounds = Bounds::new(
                point(
                    bounds.left(),
                    bounds.top()
                        + px(drawn.grow.top(position, drawn.row_height) - drawn.scroll.max(0.)),
                ),
                size(
                    bounds.size.width - px(drawn.metrics.lane),
                    px(drawn.grow.height(position, drawn.row_height)),
                ),
            );
            let cursor = active && self.focus.cursor == Some(*index) && !self.focus.grey;
            let selected = if active {
                self.focus.selected.binary_search(index).is_ok()
            } else {
                lifted_row(view, self.held.as_deref(), *index)
            };
            let editing = self.focus.renaming == Some(*index)
                && self.focus.rename_slot.unwrap_or(Slot::Active) == view.slot;
            let enabled = view.enabled && !editing;
            let target = enabled.then(|| TrackTarget {
                slot: view.slot,
                path: view.path.clone(),
                position,
                index: *index,
                row: match row {
                    Row::Listing(row) => TargetRow::Listing(ListingRow::new(
                        self.held
                            .as_ref()
                            .expect("a listing row has a listing")
                            .listing,
                        *index,
                        position,
                        row,
                    )),
                    Row::Peek(row) => TargetRow::Peek {
                        name: row.name.clone(),
                        dir: row.dir,
                    },
                },
            });
            let id = builder.synthetic_node_id((&view.path, row.name()));
            let mut node = row_node(row.name(), selected, cursor, enabled);
            if let Some(&emblems) = paint.emblems.get(at) {
                set_emblem_description(&mut node, emblems, &self.words);
            }
            let child = viewport.push(builder, id, row_bounds, node, target);
            set_active_descendant(builder.parent_node(), child, cursor);
        }
    }
}

impl Shell {
    pub(super) fn columns_a11y_open(
        &mut self,
        side: usize,
        target: &TrackTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.accessible_viewport_host(side, View::Columns, cx) else {
            return;
        };
        let Some(columns) = &host.columns else {
            return;
        };
        let Some(painter) = columns.painters.get(target.slot) else {
            return;
        };
        let paint = painter.borrow();
        let Some(drawn) = &paint.drawn else {
            return;
        };
        let view = drawn.view();
        if !Rc::ptr_eq(&drawn.tracks, columns.area.tracks())
            || !view.enabled
            || view.path != target.path
            || drawn.row_at(target.position) != Some(target.index)
            || paint.prepared(target.index).is_none()
        {
            return;
        }
        match &target.row {
            TargetRow::Listing(row)
                if row.matches(host) && self.renaming_row(side) != Some(row.index) =>
            {
                drop(paint);
                self.open_accessible_listing_row(side, row.index, window, cx);
            }
            TargetRow::Peek { name, dir } => {
                if !row_at(&view.rows, None, target.index)
                    .is_some_and(|row| row.name() == name && row.dir() == *dir)
                {
                    return;
                }
                let path = crate::navigation::history::join(&view.path, name);
                drop(paint);
                self.focus_pane(side, cx);
                window.focus(&self.focus, cx);
                self.keyboard.context = flea::keys::Context::Listing;
                if *dir {
                    let _ = self.user_step(side, Step::OpenPlace(path), window, cx);
                } else {
                    self.open_file(side, path, window, cx);
                }
                self.sync_columns(window, cx);
                cx.notify();
            }
            _ => {}
        }
    }
}
