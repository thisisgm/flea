//! A viewport Click opens a live row through the normal listing actions.
use super::PaneOwner;
use crate::{
    state::Shell,
    window::{dispatch::Order, input::ActionEvent, pane::PaneHost, startup::View},
};
use flea::protocol::RowFacts;
use gpui::{
    accesskit::{Action, AriaCurrent, Node},
    App, Context, Role, Window,
};

pub(crate) type ClickRow = std::rc::Rc<dyn Fn(&ListingRow, &mut Window, &mut App)>;

pub struct ListingRow {
    pub(crate) listing: usize,
    pub index: usize,
    pub position: usize,
    pub name: String,
    dir: bool,
    size: u64,
    mtime: i64,
}

impl ListingRow {
    pub(crate) fn new(listing: usize, index: usize, position: usize, row: &RowFacts) -> Self {
        Self {
            listing,
            index,
            position,
            name: row.name.clone(),
            dir: row.dir,
            size: row.size,
            mtime: row.mtime,
        }
    }

    pub(crate) fn matches(&self, host: &PaneHost) -> bool {
        let held = &host.pane.held;
        held.listing == self.listing
            && host
                .filter
                .shown
                .as_ref()
                .map_or(Some(self.position), |rows| rows.get(self.position).copied())
                == Some(self.index)
            && held.row(self.index).is_some_and(|row| {
                row.name == self.name
                    && row.dir == self.dir
                    && row.size == self.size
                    && row.mtime == self.mtime
            })
    }
}

pub(crate) fn row_node(name: &str, selected: bool, cursor: bool, enabled: bool) -> Node {
    let mut node = Node::new(Role::ListItem);
    node.set_label(crate::row::shown_name(name).as_ref());
    node.set_selected(selected);
    if cursor {
        node.set_aria_current(AriaCurrent::True);
    }
    if enabled {
        node.add_action(Action::Click);
    } else {
        node.set_disabled();
    }
    node
}

pub(crate) fn set_emblem_description(
    node: &mut Node,
    emblems: flea::ui_logic_plugin_settings::emblems::EmblemPair,
    words: &crate::row::format::Words,
) {
    let badges: Vec<&str> = emblems
        .into_iter()
        .flatten()
        .map(|emblem| words.emblem_label(emblem))
        .collect();
    if !badges.is_empty() {
        node.set_description(badges.join(", "));
    }
}

impl PaneOwner {
    pub(crate) fn handler<T: 'static>(
        &self,
        activate: fn(&mut Shell, usize, &T, &mut Window, &mut Context<Shell>),
    ) -> impl Fn(&T, &mut Window, &mut App) + Clone + 'static + use<T> {
        let shell = self.shell.clone();
        let side = self.side;
        move |target, window, cx| {
            let _ = shell.update(cx, |shell, cx| activate(shell, side, target, window, cx));
        }
    }
}

impl Shell {
    pub(crate) fn accessible_viewport_host(
        &self,
        side: usize,
        view: View,
        cx: &App,
    ) -> Option<&PaneHost> {
        let shown = self.shown_view();
        let dual_list = shown == View::Dual && view == View::List;
        if (!dual_list && (side != self.focus_side || shown != view))
            || self.cover(side).is_some()
            || self.input_blocked(cx)
            || cx.has_active_drag()
        {
            return None;
        }
        self.panes[side].as_ref().filter(|host| {
            host.drawn_view == Some(view)
                && !host.stopped
                && !host.pane.busy()
                && !host.nav.gate.blocks_listing_activation()
                && host.pane.state.kind == crate::pane::states::Kind::Ready
        })
    }

    pub(crate) fn open_accessible_listing_row(
        &mut self,
        side: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.pane.cursor = index;
        host.nav.clear_locating_size_marks();
        host.input.selection.only(&mut host.selected, index);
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
