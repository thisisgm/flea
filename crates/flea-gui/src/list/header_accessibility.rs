//! Visible sort titles and the same sort command the header's pointer tap uses.
use super::*;
use crate::{accessibility::Viewport, state::Shell, window::navigate::Step};
use gpui::{
    accesskit::{Action, Node, SortDirection},
    A11ySubtreeBuilder, Context, Role,
};

impl HeaderElement {
    pub(super) fn accessible_columns(
        &self,
        frame: &HeaderFrame,
        viewport: &mut Viewport<&'static str>,
        builder: &mut A11ySubtreeBuilder,
    ) {
        let state = self.state.borrow();
        let bounds = viewport.bounds;
        for (key, node, cell) in columns(frame, &state.view, self.owner.is_some(), self.name_only) {
            let rect = Bounds::new(
                point(bounds.left() + px(cell.x), bounds.top()),
                size(px(cell.width), bounds.size.height),
            );
            let click = self
                .owner
                .as_ref()
                .filter(|_| !state.view.searching && !self.name_only)
                .map(|_| key);
            let id = builder.synthetic_node_id(key);
            viewport.push(builder, id, rect, node, click);
        }
    }

    pub(super) fn accessible_actions(
        &self,
        viewport: &mut Viewport<&'static str>,
        window: &mut Window,
    ) {
        if let Some(owner) = &self.owner {
            let shell = owner.shell.clone();
            let side = owner.side;
            viewport.register(window, move |key, window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.header_a11y_sort(side, key, window, cx)
                });
            });
        }
    }
}

fn columns<'a>(
    frame: &'a HeaderFrame,
    view: &'a ListView,
    has_owner: bool,
    plain: bool,
) -> impl Iterator<Item = (&'static str, Node, Cell)> + 'a {
    // Left to right as drawn, so a reader meets the titles in the order they stand.
    let titles = std::iter::once(None).chain(frame.layout.drawn().map(Some));
    titles.filter_map(move |column| {
        let key = sort_key(column)?;
        let cell = HeaderState::title_cell(&frame.layout, &frame.metrics, column, view.dual)
            .filter(|cell| cell.width > 0.)?;
        if plain {
            let mut node = Node::new(Role::ColumnHeader);
            node.set_label(words::label(view, column));
            return Some((key, node, cell));
        }
        let mut node = Node::new(Role::Button);
        node.set_label(words::label(view, column));
        if view.searching {
            node.set_disabled();
        } else if has_owner {
            node.add_action(Action::Click);
        }
        if !view.recent && view.order.key == key {
            let (direction, description) = if view.order.desc {
                (SortDirection::Descending, &view.words.sorted_descending)
            } else {
                (SortDirection::Ascending, &view.words.sorted_ascending)
            };
            node.set_sort_direction(direction);
            node.set_description(description.as_str());
        }
        Some((key, node, cell))
    })
}

impl Shell {
    fn header_a11y_sort(
        &mut self,
        side: usize,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.list_header_visible(side)
            || self.cover(side).is_some()
            || self.card_holds_keyboard(cx)
        {
            return;
        }
        let can_sort = self.panes[side].as_ref().is_some_and(|host| {
            if host.stopped || host.pane.state.search {
                return false;
            }
            let state = host.list.borrow();
            words::CELLS.into_iter().any(|column| {
                sort_key(column) == Some(key)
                    && HeaderState::title_cell(
                        &state.header.drawn.layout,
                        &state.drawn.metrics,
                        column,
                        state.view.dual,
                    )
                    .is_some_and(|cell| cell.width > 0.)
            })
        });
        if can_sort {
            let _ = self.step(side, Step::SortColumn(key.into()), window, cx);
        }
    }
}

#[cfg(test)]
#[path = "header_accessibility_tests.rs"]
mod tests;
