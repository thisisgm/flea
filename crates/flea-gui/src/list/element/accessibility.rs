//! List rows reuse the visible paint snapshot and the shell's normal Open action.
use super::*;
use crate::{
    accessibility::{listing::ListingRow, set_active_descendant, Viewport},
    list::RowState,
    state::Shell,
    window::startup::View,
};
use gpui::{
    accesskit::{Action, AriaCurrent, Node},
    A11ySubtreeBuilder, Context, Role,
};

pub struct Accessible {
    viewport: Viewport<ListingRow>,
    rows: Vec<Row>,
}

struct Row {
    bounds: Bounds<Pixels>,
    node: Node,
    target: ListingRow,
    focused: bool,
}

impl Accessible {
    pub(super) fn new(bounds: Bounds<Pixels>, window: &Window) -> Self {
        Self {
            viewport: Viewport::new(bounds, window),
            rows: Vec::new(),
        }
    }
}

impl ListElement {
    pub(super) fn record_accessible_row(
        &self,
        accessible: &mut Accessible,
        facts: &flea::protocol::RowFacts,
        (position, index): (usize, usize),
        state: RowState,
        (emblems, words): (
            flea::ui_logic_plugin_settings::emblems::EmblemPair,
            &crate::row::format::Words,
        ),
        row_height: f32,
    ) {
        let grow = self.states.grow;
        let viewport = accessible.viewport.bounds;
        let top = grow.top(position, row_height) - self.scroll_y;
        let height = grow.height(position, row_height);
        accessible.rows.push(Row {
            bounds: Bounds::new(
                point(viewport.left(), viewport.top() + px(top)),
                size(viewport.size.width, px(height)),
            ),
            node: row_node(facts, state, emblems, words),
            target: ListingRow::new(self.held.listing, index, position, facts),
            focused: state.cursor && self.states.focused,
        });
    }

    pub(super) fn accessible_rows(
        &self,
        accessible: &mut Accessible,
        builder: &mut A11ySubtreeBuilder,
    ) {
        for Row {
            bounds,
            node,
            target,
            focused,
        } in accessible.rows.drain(..)
        {
            let id = builder.synthetic_node_id((&self.accessible_path, &target.name));
            let node = accessible
                .viewport
                .push(builder, id, bounds, node, Some(target));
            set_active_descendant(builder.parent_node(), node, focused);
        }
    }

    pub(super) fn accessible_actions(&self, accessible: &mut Accessible, window: &mut Window) {
        if let Some(owner) = &self.owner {
            accessible
                .viewport
                .register(window, owner.handler(Shell::list_a11y_open));
        } else if let Some(click) = &self.a11y_click {
            let click = click.clone();
            accessible
                .viewport
                .register(window, move |target, window, cx| click(target, window, cx));
        }
    }
}

fn row_node(
    facts: &flea::protocol::RowFacts,
    state: RowState,
    emblems: flea::ui_logic_plugin_settings::emblems::EmblemPair,
    words: &crate::row::format::Words,
) -> Node {
    let display = crate::list::outline::display(facts);
    let mut node = Node::new(Role::ListItem);
    node.set_label(crate::row::shown_name(&display.name).as_ref());
    let badges: Vec<&str> = emblems
        .into_iter()
        .flatten()
        .map(|emblem| words.emblem_label(emblem))
        .collect();
    if !badges.is_empty() {
        node.set_description(badges.join(", "));
    }
    node.set_selected(state.selected);
    node.add_action(Action::Click);
    if state.cursor {
        node.set_aria_current(AriaCurrent::True);
    }
    node
}

impl Shell {
    fn list_a11y_open(
        &mut self,
        side: usize,
        target: &ListingRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.accessible_viewport_host(side, View::List, cx) else {
            return;
        };
        if target.matches(host) {
            self.open_accessible_listing_row(side, target.index, window, cx);
        }
    }
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
