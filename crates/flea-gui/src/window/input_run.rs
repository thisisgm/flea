//! A resolved key action from the dispatch point on, the path a key press and an outside action id share.
use super::ActionEvent;
use crate::{
    pane::requests,
    state::Shell,
    window::{dispatch::Order, user_keys::Bound},
};
use flea::keys::Match;
use gpui::{Context, KeyDownEvent, Modifiers, Window};

/// How a resolved key action ended: Kept leaves the key to propagate, Busy met a listing in flight, Unclaimed found no owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyRun {
    Ran,
    Kept,
    Busy,
    Unclaimed,
}

/// Exposed row-targeted menu commands that both consume rows and block OS key auto-repeat.
fn row_menu_command(action: &str) -> bool {
    matches!(
        action,
        "showOriginal"
            | "openWith"
            | "run"
            | "openAsText"
            | "makeExecutable"
            | "moveTo"
            | "copyTo"
            | "permissions"
            | "compare"
            | "compress"
            | "compressPassword"
            | "extract"
            | "convert"
            | "combineImages"
            | "flashDrive"
            | "clearTags"
            | "addToShelf"
            | "runScript"
            | "taildrop"
            | "airdrop"
            | "flux"
            | "localsend"
            | "sendRclone"
            | "dropbox"
            | "sharelink"
    ) || is_tag_slot(action)
}

pub(crate) fn is_tag_slot(action: &str) -> bool {
    matches!(
        action
            .strip_prefix("tag")
            .and_then(|n| n.parse::<u8>().ok()),
        Some(1..=7)
    )
}

/// Actions that must never fire on OS key auto-repeat (`is_held == true`).
pub(crate) fn held_blocked(action: &str) -> bool {
    row_menu_command(action)
        || matches!(
            action,
            "trashArm"
                | "trash"
                | "deletePermanently"
                | "cut"
                | "paste"
                | "movePaste"
                | "copyToOther"
                | "moveToOther"
                | "pasteLink"
                | "pasteAbsoluteLink"
                | "pasteHardLink"
                | "duplicate"
                | "open"
                | "openTab"
                | "newFolder"
                | "newFile"
                | "windowNew"
                | "tabNew"
                | "tabClose"
                | "openTerminal"
                | "openAgent"
                | "undo"
                | "redo"
                | "escape"
                | "preview"
                | "quickLookInfo"
                | "viewDual"
                | "togglePreview"
                | "toggleHidden"
                | "swapPanes"
                | "openInOtherPane"
                | "openTrash"
                | "addFavourite"
                | "toggleLangMarks"
                | "extThumbs"
                | "sort"
                | "sortName"
                | "sortSize"
                | "sortModified"
                | "sortCreated"
                | "sortKind"
                | "sortDefault"
                | "toggleFilterPin"
                | "restoreAll"
                | "emptyTrash"
                | "updateFlea"
        )
        || flea::keys::actions::is_window_command(action)
}

pub(crate) fn pane_action(action: &str) -> bool {
    matches!(
        action,
        "filter" | "jumpTo" | "search" | "searchContents" | "undo" | "redo" | "viewDual"
    )
}

pub(crate) fn shortcut_action(table: Match, custom: Option<&Option<Bound>>) -> &'static str {
    match custom {
        Some(Some(Bound::Builtin(action))) => action,
        Some(_) => "",
        None => table.action(),
    }
}

impl Shell {
    pub(crate) fn listing_shortcut(&self, event: &KeyDownEvent, window: &Window) -> Match {
        self.keyboard.lookup(
            self.key_preset(),
            flea::keys::Context::Listing,
            event,
            window.modifiers(),
            window.layout_mirrored(),
        )
    }

    /// The user answer for one table lookup, including a removal.
    pub(crate) fn shortcut_override(
        &self,
        table: Match,
        event: &KeyDownEvent,
        held: Modifiers,
    ) -> Option<Option<Bound>> {
        let preset = self.key_preset();
        match table {
            Match::Action(action) => self.user_override(preset, event, held, action),
            Match::Unbound => self.user_key(preset, event, held).map(Some),
            Match::Suppressed => None,
        }
    }

    pub(crate) fn window_shortcut(&self, event: &KeyDownEvent, window: &Window) -> &'static str {
        let table = self.listing_shortcut(event, window);
        if !matches!(table, Match::Action(_)) {
            return "";
        }
        let custom = self.shortcut_override(table, event, window.modifiers());
        shortcut_action(table, custom.as_ref())
    }

    /// A resolved key action from the point a key and an outside `flea --action` share; Unclaimed is the status line's refusal.
    pub(crate) fn run_key_action(
        &mut self,
        action: &'static str,
        seat: flea::keys::sequence::Seat,
        pair_armed: bool,
        arm_live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> KeyRun {
        // The window answers whatever its listing is doing.
        if self.window_control_action(action, window, cx) {
            return KeyRun::Ran;
        }
        let side = self.focus_side;
        let cursor_key = self.keyboard.context == flea::keys::Context::Listing
            && (crate::input::actions::held(action).is_some()
                || matches!(
                    action,
                    "cursorLeft" | "cursorRight" | "extendLeft" | "extendRight"
                ));
        let before = self.panes[side].as_mut().map(|host| {
            if cursor_key {
                host.nav.gate.navigating(host.pane.now());
            }
            host.pane.cursor
        });
        let event = ActionEvent {
            action,
            seat,
            pair_armed,
            context: self.keyboard.context,
        };
        let result = self.dispatch_key_action(event, arm_live, window, cx);
        if cursor_key && result == KeyRun::Ran {
            self.record_cursor_step(side, before);
        }
        result
    }

    pub(crate) fn record_cursor_step(&mut self, side: usize, before: Option<usize>) {
        if let Some(host) = self.panes[side]
            .as_mut()
            .filter(|host| before.is_some_and(|row| row != host.pane.cursor))
        {
            host.nav.gate.navigating(host.pane.now());
            host.input.cursor_settle.step(&host.pane);
        }
    }

    fn dispatch_key_action(
        &mut self,
        event: ActionEvent,
        arm_live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> KeyRun {
        let action = event.action;
        if action == "escape"
            && self.keyboard.context == flea::keys::Context::Listing
            && self.escape_pending_input()
        {
            return KeyRun::Ran;
        }
        if let Some(host) = &mut self.panes[self.focus_side] {
            host.prune_jump();
        }
        let Some(host) = &self.panes[self.focus_side] else {
            return KeyRun::Unclaimed;
        };
        let listing = self.keyboard.context == flea::keys::Context::Listing;
        // Horizontal extension belongs to Grid; other listing views leave these keys idle.
        if listing
            && self.view != crate::window::startup::View::Grid
            && matches!(action, "extendLeft" | "extendRight")
        {
            return KeyRun::Kept;
        }
        let busy = host.pane.busy();
        let pending_targets = host.row_targets_pending();
        let silent = host.pane.swap.retains_rows() && crate::input::actions::held(action).is_some();
        // Search keeps its unavailable listing controls silent, even while a query is in flight.
        if matches!(action, "filter" | "sortNext" | "sortReverse")
            && self.search_action(action, window, cx)
        {
            return KeyRun::Ran;
        }
        if listing && action == "escape" && self.escape_cancels_arm(arm_live, cx) {
            return KeyRun::Kept;
        }
        // A listing out swallows every row action, modified or not, but the answered list.
        if matches!(action, "focusNext" | "focusPrevious") {
            if !self.dual_tab(action == "focusNext", window, cx) {
                self.input_action(action, window, cx);
            }
            // Focus out is reported at a draw, which a walk back within the same frame never shows.
            if !self.dual_focus.rail.contains_focused(window, cx) {
                self.keep_rail_keyboard();
            }
            return KeyRun::Ran;
        }
        if crate::dual::focuses_pane(action) {
            self.focus_drawn_pane(action, window, cx);
            return KeyRun::Ran;
        }
        if listing && self.hold_cursor_key(action) {
            return KeyRun::Ran;
        }
        if listing && pending_targets && consumes_rows(action) {
            self.status_note(&self.locale.catalog.tr("pane.busy"), cx);
            return KeyRun::Busy;
        }
        if listing && requests::swallows(busy, action) {
            if !silent {
                self.status_note(&self.locale.catalog.tr("pane.busy"), cx);
            }
            return KeyRun::Busy;
        }
        // A standing filter takes its keys ahead of the key-only handlers; the listing family runs them.
        if !self.filter_claims(action, cx) && self.key_only_action(action, window, cx) {
            return KeyRun::Ran;
        }
        let event = ActionEvent {
            context: self.keyboard.context,
            ..event
        };
        if self.dispatch_claimed(Order::Action(event), window, cx) {
            KeyRun::Ran
        } else {
            KeyRun::Unclaimed
        }
    }

    /// The key-only handlers that run before the dispatch point; true when one took the action.
    fn key_only_action(
        &mut self,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::window::startup::View;
        if self.search_action(action, window, cx)
            || self.as_user_input(cx, |shell, cx| {
                shell.trash_action(action, window, cx) || shell.trash_escape(action, window, cx)
            })
            || self.settings_action(action, window, cx)
            || self.grid_key(action, cx)
            || ((action == "escape" || self.view != View::Dual || self.focus.is_focused(window))
                && self.input_action(action, window, cx))
            || self.operation_action(action, cx)
            || self.clipboard_action(action, window, cx)
        {
            return true;
        }
        if action == "menu" {
            self.cursor_menu_key(window, cx);
        } else if action == "autofitColumns" {
            self.fit_list_columns(window, cx);
        } else if action == "pathBar" {
            self.chrome_action(action, window, cx);
        } else if action == "windowNew" {
            self.new_window();
        } else if action == "eject" {
            self.release_device(false, cx);
        } else if action == "print" {
            // keys.toml's ctrl-p row (the menu's Print hint); Print claims a refusal as well as an opened card.
            self.output_print_key(window, cx);
        } else if action == flea::ui_logic_custom_actions::agent::ID {
            self.agent_key(cx);
        } else if let Some(view) = match action {
            "viewList" => Some(View::List),
            "viewColumns" => Some(View::Columns),
            "viewGrid" => Some(View::Grid),
            "viewDual" => Some(View::Dual),
            _ => None,
        } {
            self.set_view(view, window, cx);
        } else {
            return false;
        }
        true
    }
}

fn consumes_rows(action: &str) -> bool {
    row_menu_command(action)
        || matches!(
            action,
            "open"
                | "openTab"
                | "openInPlace"
                | "closeInPlace"
                | "rename"
                | "tags"
                | "duplicate"
                | "trash"
                | "trashArm"
                | "deletePermanently"
                | "carry"
                | "copy"
                | "copyToOther"
                | "moveToOther"
                | "cut"
                | "cutArm"
                | "copyAs"
                | "copyPath"
                | "copyRelative"
                | "copyName"
                | "copyStem"
                | "copyUri"
                | "copyQuoted"
                | "properties"
                | "preview"
                | "loadPreview"
                | "pageForward"
                | "reveal"
                | "menu"
                | "print"
                | "openAgent"
        )
}
