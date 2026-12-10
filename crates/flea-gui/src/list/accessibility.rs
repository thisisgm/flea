//! List rows reuse the visible paint snapshot and the shell's normal Open action.
use super::*;
use crate::{
    accessibility::Viewport,
    list::RowState,
    state::Shell,
    window::{dispatch::Order, input::ActionEvent, startup::View},
};
use gpui::{
    accesskit::{Action, AriaCurrent, Node},
    A11ySubtreeBuilder, Context, Role,
};

struct RowTarget {
    listing: usize,
    index: usize,
    position: usize,
    name: String,
}

pub struct Accessible {
    viewport: Viewport<RowTarget>,
    rows: Vec<Row>,
}

struct Row {
    bounds: Bounds<Pixels>,
    node: Node,
    target: RowTarget,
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
            node: row_node(facts, state),
            target: RowTarget {
                listing: self.held.listing,
                index,
                position,
                name: facts.name.clone(),
            },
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
            if let Some(id) = node.filter(|_| focused) {
                builder.parent_node().set_active_descendant(id);
            }
        }
    }

    pub(super) fn accessible_actions(&self, accessible: &mut Accessible, window: &mut Window) {
        if let Some(owner) = &self.owner {
            let shell = owner.shell.clone();
            let side = owner.side;
            accessible
                .viewport
                .register(window, move |target, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.list_a11y_open(side, target, window, cx)
                    });
                });
        }
    }
}

fn row_node(facts: &flea::protocol::RowFacts, state: RowState) -> Node {
    let display = crate::list::outline::display(facts);
    let mut node = Node::new(Role::ListItem);
    node.set_label(crate::row::shown_name(&display.name).as_ref());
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
        target: &RowTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.shown_view(), View::List | View::Dual)
            || (side == 1 && self.view != View::Dual)
            || self.slots.covers[side].is_some()
            || self.input_blocked(cx)
        {
            return;
        }
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.stopped
            || host.pane.busy()
            || host.pane.held.listing != target.listing
            || host
                .filter
                .shown
                .as_ref()
                .map_or(Some(target.position), |rows| {
                    rows.get(target.position).copied()
                })
                != Some(target.index)
            || host
                .pane
                .held
                .row(target.index)
                .is_none_or(|row| row.name != target.name)
        {
            return;
        }
        host.pane.cursor = target.index;
        host.input.selection.only(&mut host.selected, target.index);
        host.input.pulled = None;
        host.nav.landed = None;
        let reveal = host.search.owner.session.reveals_on_activate();
        self.focus_pane(side, cx);
        window.focus(&self.focus, cx);
        if reveal {
            self.search_action("reveal", window, cx);
        } else {
            self.dispatch(
                Order::Action(ActionEvent::bare("open", flea::keys::Context::Listing)),
                window,
                cx,
            );
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
