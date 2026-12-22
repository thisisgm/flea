//! Find's mounted platform adapter: the shared query input routed to this pane's search.
use super::{Host, Search};
use crate::{path::entry::Entry, state::Shell, strips::query_input};
use gpui::{Context, Window};
use std::{cell::RefCell, rc::Rc};

pub enum FindRoute {}

pub type QueryInput = query_input::QueryInput<FindRoute>;

impl query_input::Route for FindRoute {
    type Owner = Shell;

    fn focused(shell: &Shell, side: usize, window: &Window, cx: &gpui::App) -> bool {
        shell.focus_side == side && shell.focus.is_focused(window) && !shell.input_blocked(cx)
    }
    fn menu(
        owner: gpui::WeakEntity<Shell>,
        side: usize,
        session: u64,
        bounds: gpui::Bounds<gpui::Pixels>,
        window: &mut Window,
    ) {
        query_input::menu_press(owner, side, session, bounds, window);
    }

    fn owns(shell: &Shell, side: usize, entry: &Rc<RefCell<Entry>>) -> bool {
        shell.panes[side].as_ref().is_some_and(|host| {
            host.search.owner.typing() && Rc::ptr_eq(&host.search.owner.entry, entry)
        })
    }

    fn commit(
        shell: &mut Shell,
        side: usize,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let commit = |search: &mut Search, host: &mut dyn Host| {
            search.commit_query(generation, host);
        };
        shell.as_user_input(cx, |shell, cx| {
            shell.search_update(side, None, commit, window, cx)
        });
    }

    fn redraw(_: &mut Shell, _: usize, cx: &mut Context<Shell>) {
        cx.notify();
    }
}
