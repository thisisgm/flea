//! Platform text input adapter for the fuzzy jump strip.
use crate::{
    g2::listing_filter::input::FilterRoute,
    path::entry::Entry,
    state::Shell,
    strips::query_input::{self, Route},
};
use gpui::{Context, Window};
use std::{cell::RefCell, rc::Rc};

pub enum JumpRoute {}

pub type JumpInput = query_input::QueryInput<JumpRoute>;

impl Route for JumpRoute {
    type Owner = Shell;

    fn focused(shell: &Shell, side: usize, window: &Window, cx: &gpui::App) -> bool {
        FilterRoute::focused(shell, side, window, cx)
    }

    fn owns(shell: &Shell, side: usize, entry: &Rc<RefCell<Entry>>) -> bool {
        shell.panes[side].as_ref().is_some_and(|host| {
            host.jump.owner.typing()
                && !host.search.owner.active()
                && Rc::ptr_eq(&host.jump.owner.entry, entry)
        })
    }

    fn commit(
        shell: &mut Shell,
        side: usize,
        generation: u64,
        _: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        shell.jump_update(side, |jump, pane| jump.commit_query(generation, pane), cx);
    }

    fn redraw(shell: &mut Shell, side: usize, cx: &mut Context<Shell>) {
        shell.jump_update(side, |_, _| None, cx);
    }
}
