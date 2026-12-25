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

    pub(crate) fn flyout_keep(&self) -> &str {
        self.menu
            .flyout_kept
            .or(self.menu.flyout)
            .filter(|a| !matches!(*a, "copyAs" | "pasteAs"))
            .unwrap_or("")
    }

    pub(crate) fn effective_menu_hidden(&self) -> Vec<String> {
        self.hidden_keeping(self.flyout_keep())
    }

    fn hidden_keeping(&self, keep: &str) -> Vec<String> {
        let mut hidden = if self.menu.from_sheet {
            Vec::new()
        } else {
            self.menu_hidden()
        };
        if !keep.is_empty() {
            let keep_id = hidden_id_for_action(keep);
            hidden.retain(|id| {
                flea::ui_logic_context_menus::rows::canonical_hidden_id(id) != keep_id
            });
        }
        hidden
    }

    pub(crate) fn menu_entries(&self) -> Vec<Entry> {
        self.menu_entries_keeping(self.flyout_keep())
    }

    /// The live rows a chosen leaf is checked against: MenuContext.js validateChoice keeps a hidden row whose flyout c or P opened alone.
    pub(crate) fn menu_choice_entries(&self, action: &str, leaf: &str) -> Vec<Entry> {
        let lone = !leaf.is_empty()
            && !flea::ui_logic_context_menus::rows::flyout_entries(action).is_empty();
        self.menu_entries_keeping(if lone { action } else { self.flyout_keep() })
    }

    fn menu_entries_keeping(&self, keep: &str) -> Vec<Entry> {
        if let Some(rows) = self.tab_menu_entries() {
            return rows;
        }
        if self.menu.text.is_some() {
            return self.rename_menu_entries();
        }
        if let Some(target) = &self.menu.rail {
            return target.rows();
        }
        if let Some(entries) = self.place_menu_entries() {
            return entries;
        }
        let Some(capture) = &self.menu.captured else {
            return Vec::new();
        };
        if self.menu.header {
            return self.header_menu_entries(capture.side);
        }
        let hidden = self.hidden_keeping(keep);
        self.listing_menu_entries_for(
            capture.side,
            capture.background,
            self.menu.context.clone(),
            hidden,
            keep == "runScript",
        )
    }

    /// The listing menu's rows for a context and hidden set; the keyboard sheet passes none hidden so it finds every row.
    pub(crate) fn listing_menu_entries(
        &self,
        side: usize,
        background: bool,
        context: MenuContext,
        hidden: Vec<String>,
    ) -> Vec<Entry> {
        self.listing_menu_entries_for(side, background, context, hidden, false)
    }

    /// True while a key-requested flyout's asynchronous discovery is still in flight and its row is not ready yet.
    pub(crate) fn flyout_waiting(&self, side: usize, entries: &[Entry]) -> bool {
        let Some(action) = self.menu.flyout else {
            return false;
        };
        match action {
            "tags" => self.menu.tags_reading,
            "openWith" | "runScript" => self.menu.reading,
            "compress" => {
                self.output.archive[side].is_none() && self.menu.providers.asked[side] != 0
            }
            "taildrop" | "airdrop" | "flux" | "localsend" | "sendRclone" => {
                if matches!(
                    crate::g2::context_menus::menu::choice::submenu_for(
                        action,
                        entries,
                        self.menu.context.clipboard_available,
                    ),
                    flea::ui_logic_context_menus::rows::Submenu::Row(_)
                ) {
                    return false;
                }
                match action {
                    "sendRclone" => self.menu.rclone[side].borrow().is_asking(),
                    "taildrop" => {
                        self.menu.providers.asked[side] != 0
                            || self.menu.providers.sides[side].taildrop_refreshing()
                    }
                    "localsend" => {
                        self.menu.providers.asked[side] != 0
                            || (self.menu.providers.sides[side].localsend_checking()
                                && !self.menu.providers.sides[side].localsend_answered())
                    }
                    "flux" => {
                        self.menu.providers.asked[side] != 0
                            || self.menu.providers.sides[side].flux_checking()
                    }
                    "airdrop" => {
                        self.menu.providers.asked[side] != 0
                            || self.menu.providers.airdrop.doctor_waiting()
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Refreshes an open menu card; if a key-opened flyout loses its parent row, closes the menu so Enter never runs another row.
    pub(crate) fn refresh_open_menu(
        &mut self,
        side: usize,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let had_kept =
            self.menu.flyout_kept.is_some() && self.menu.menu.borrow().keyboard_flyout().is_some();
        let Some(host) = self.panes[side].as_ref() else {
            return false;
        };
        let list = host.list.borrow();
        let env = self.menu_env(&list.typeface);
        let changed = self.menu.menu.borrow_mut().refresh(entries, &env, window);
        drop(list);
        if had_kept && self.menu.menu.borrow().flyout.is_none() {
            self.menu_outcome(
                crate::g2::context_menus::menu::Outcome::Refused("menu.refusal.unavailable"),
                window,
                cx,
            );
            return true;
        }
        changed
    }
}

pub(crate) fn hidden_id_for_action(action: &str) -> &str {
    if let Some(role) = crate::g2::plugins::menu::send_role(action) {
        return role.menu_id();
    }
    match action {
        "openWith" => "openwith",
        "addToShelf" => "shelf",
        "moveTo" => "moveto",
        "copyTo" => "copyto",
        "deletePermanently" => "delete",
        other => flea::ui_logic_context_menus::rows::canonical_hidden_id(other),
    }
}
