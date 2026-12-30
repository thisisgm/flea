//! The clipboard keys the verbs do not cover: Copy path, the folder path, and the Copy as and Paste as flyouts.
use super::Order;
use crate::{state::Shell, window::paste_path::say};
use flea::{
    keys::Context as Keys, ui_logic_context_menus::copyas, ui_logic_status_feedback::status::Hint,
};
use gpui::{ClipboardItem, Context, Window};

pub(super) fn run(
    shell: &mut Shell,
    order: &Order,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    match order {
        Order::Action(event) if event.context == Keys::Listing => {
            key(shell, event.action, window, cx)
        }
        _ => false,
    }
}

// Format.js shellQuoted: a path of plain characters stays bare, any other is single quoted.
fn shell_quoted(path: &str) -> String {
    let plain = !path.is_empty()
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b));
    if plain {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

// Y's text for the folder: a name that is not UTF-8 goes out as Copy As's $'...' bytes, never as its NUL tail.
fn folder_text(path: &str) -> String {
    if flea::bytename::is_exact(path) {
        copyas::one(path, copyas::Format::Quoted, "")
    } else {
        shell_quoted(path)
    }
}

// Focus.js:212-240: the listing keys; copy, cut and paste run through the Clipboard's own key hook before dispatch.
fn key(
    shell: &mut Shell,
    action: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let side = shell.focus_side;
    match action {
        "copyRelative"
            if shell.panes[side].as_ref().is_some_and(|host| {
                host.recent.on || flea::ui_logic_picker_portal::is_recent(host.pane.place())
            }) =>
        {
            say(shell, side, "menu.refusal.unavailable", cx);
        }
        "copyPath" | "copyRelative" | "copyName" | "copyStem" | "copyUri" | "copyQuoted" => {
            shell.clipboard_copy_as(action, window, cx)
        }
        // Pane.qml copyDirPath: the folder the pane shows, shell quoted, as text.
        "copydirpath" => {
            // A page over the folder names itself, so its hidden path is never what Y copies.
            if shell.held_cover(side, cx).is_none()
                && let Some(host) = &shell.panes[side]
            {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string(folder_text(host.pane.path())),
                );
            }
        }
        // Pane.qml openCopyAs: the cursor row's menu opens on its Copy as flyout.
        "copyAs" => {
            let row = shell.panes[side]
                .as_ref()
                .is_some_and(|host| host.pane.held.row(host.pane.cursor).is_some());
            if row {
                shell.open_flyout("copyAs", window, cx);
            } else if !shell.open_unloaded_cursor(side, "copyAs", window, cx) {
                say(shell, side, "clipboard.no_cursor_row", cx);
            }
        }
        // Focus.js pasteAs: Recent is a history, so P refuses there before any menu.
        "pasteAs"
            if shell.panes[side].as_ref().is_some_and(|host| {
                host.recent.on || flea::ui_logic_picker_portal::is_recent(host.pane.place())
            }) =>
        {
            say(shell, side, flea::ui_logic_file_clipboard::RECENT_PASTE, cx);
        }
        // Pane.qml openPasteAs: an empty clipboard says so instead of opening a greyed flyout.
        "pasteAs" if !shell.clipboard.board.available() => {
            say(shell, side, "menu.refusal.empty_clipboard", cx);
        }
        "pasteAs" => shell.open_flyout("pasteAs", window, cx),
        "tags" => shell.open_tags_menu(window, cx),
        _ => return false,
    }
    true
}

impl Shell {
    /// The copy mark after the path: Y's text for the focused folder, then the status line names the path.
    pub(crate) fn copy_address(&mut self, cx: &mut Context<Self>) {
        let side = self.focus_side;
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let path = host.pane.path().to_owned();
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(folder_text(&path)),
        );
        let sentence = self.locale.catalog.tr_args(
            "jobs.done.clip_copied",
            &[flea::bytename::display(&path).as_ref()],
        );
        host.status = sentence.clone().into();
        self.status_messages(cx, |messages, now| {
            messages.say(&sentence, false, "", Hint::None, now)
        });
        cx.notify();
    }

    /// c and P from the listing: the cursor menu opens, then its flyout once the menu has its rows.
    pub(crate) fn open_flyout(
        &mut self,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.focus_side;
        // The paste keys' own rule: a cursor row not read yet names no folder, so it never falls back to the pane's.
        if action == "pasteAs" && self.cursor_paste_folder(side).is_none() {
            return self.paste_waits(side, cx);
        }
        let background = action == "sort"
            || (action == "pasteAs"
                && self.locked_folder(side).is_none()
                && self.panes[side]
                    .as_ref()
                    .is_some_and(|host| host.pane.held.row(host.pane.cursor).is_none()));
        if background {
            let pane = self.geometry(window).rows(
                side,
                self.view == crate::window::startup::View::Dual,
                self.slots.strip_height_for(side),
            );
            self.open_menu(
                side,
                None,
                (pane.x + pane.width / 2., pane.y + pane.height / 2.),
                window,
                cx,
            );
        } else {
            self.menu_keyboard_open(window, cx);
        }
        if self.menu.captured.is_none() {
            return;
        }
        self.menu.flyout = Some(action);
        if !matches!(action, "copyAs" | "pasteAs") {
            self.menu.flyout_kept = Some(action);
        }
        if self.menu_opened() {
            if self.menu.flyout_kept.is_some() {
                let entries = self.menu_entries();
                if self.refresh_open_menu(side, entries, window, cx) {
                    cx.notify();
                }
            }
            self.flyout_pending(window, cx);
        }
    }

    /// The flyout a key asked for before the menu drew; the menu's refresh calls this once it opens.
    pub(crate) fn flyout_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(side) = self.menu.captured.as_ref().map(|capture| capture.side) else {
            return;
        };
        if !self.menu_opened() || self.menu.flyout.is_none() {
            return;
        }
        let entries = self.menu_entries();
        if self.flyout_waiting(side, &entries) {
            return;
        }
        let Some(action) = self.menu.flyout.take() else {
            return;
        };
        let Some(host) = self.panes[side].as_ref() else {
            return;
        };
        let list = host.list.borrow();
        let env = self.menu_env(&list.typeface);
        let outcome = self.menu_submenu(action, &env, window);
        drop(list);
        self.menu_outcome(outcome, window, cx);
    }
}

#[cfg(test)]
#[path = "tags_opener_tests.rs"]
mod tags_opener_tests;

#[cfg(test)]
mod tests {
    use super::shell_quoted;

    #[test]
    fn shell_quoting_follows_format_js() {
        assert_eq!(shell_quoted("/home/gm/a-b_c.txt"), "/home/gm/a-b_c.txt");
        assert_eq!(shell_quoted("/home/gm/My Files"), "'/home/gm/My Files'");
        assert_eq!(shell_quoted("/x/it's"), "'/x/it'\\''s'");
    }
}
