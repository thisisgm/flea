//! Menu entry points and adoption of a Columns right-click target.
use super::*;
use crate::g2::context_menus::target::PathMenu;

impl Shell {
    /// A row action that reads the listing's own cursor first takes the target a Columns right click left unselected.
    pub(crate) fn adopt_menu_target(&mut self, captured: &Captured) {
        let Some(host) = self.panes[captured.side].as_mut() else {
            return;
        };
        if captured.background
            || captured.target.is_some()
            || host.pane.held.listing != captured.listing
        {
            return;
        }
        host.pane.cursor = captured.cursor;
        if captured.rows.len() > 1 {
            *host.selected = captured.rows.clone();
        } else if host.selected != captured.rows {
            host.selected.clear();
        }
    }

    pub(crate) fn open_menu(
        &mut self,
        side: usize,
        row: Option<usize>,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_with(side, row, at, false, window, cx);
    }

    pub(crate) fn open_menu_with(
        &mut self,
        side: usize,
        row: Option<usize>,
        at: (f32, f32),
        header: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_menu(side, row, at, (header, None), window, cx);
    }

    /// Finder's right click in Columns: the menu takes the row, or the selection it is in, and the cursor stays.
    pub(crate) fn open_menu_in_place(
        &mut self,
        side: usize,
        row: usize,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_menu_kept(side, Some(row), at, (false, None, true, true), window, cx);
    }

    pub(crate) fn begin_menu(
        &mut self,
        side: usize,
        row: Option<usize>,
        at: (f32, f32),
        (header, target): (bool, Option<PathMenu>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_menu_kept(side, row, at, (header, target, false, false), window, cx);
    }
}
