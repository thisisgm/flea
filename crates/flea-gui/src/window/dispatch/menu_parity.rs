//! Listing keys that the menu rows share: langMarks, symlink target, favourites, flyouts and direct menu operations.
use super::{menus, original, Order};
use crate::state::Shell;
use flea::keys::Context as Keys;
use gpui::{Context, Window};

pub(super) fn run(
    shell: &mut Shell,
    order: &Order,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Order::Action(event) = order else {
        return false;
    };
    if event.context != Keys::Listing {
        return false;
    }
    match event.action {
        "toggleLangMarks" => menus::toggle_lang_marks(shell, window, cx),
        "showOriginal" => show_original(shell, cx),
        "addFavourite" => add_favourite(shell, window, cx),
        "openWith" | "compress" | "taildrop" | "airdrop" | "flux" | "localsend" | "sendRclone"
        | "runScript" => open_row_flyout(shell, event.action, window, cx),
        "extract" | "convert" | "combineImages" | "flashDrive" | "moveTo" | "copyTo"
        | "permissions" | "compare" | "run" | "openAsText" | "makeExecutable" | "dropbox"
        | "sharelink" => run_menu_action(shell, event.action, event.action, "", window, cx),
        "compressPassword" => run_menu_action(
            shell,
            event.action,
            "compress",
            "compressPassword",
            window,
            cx,
        ),
        "addToShelf" => {
            if !has_shelf_plugin(shell, window, cx) {
                shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
            } else {
                run_menu_action(shell, event.action, "addToShelf", "", window, cx);
            }
        }
        action if crate::window::input::is_tag_slot(action) => {
            run_menu_action(shell, action, "tags", action, window, cx)
        }
        "clearTags" => run_menu_action(shell, event.action, "tags", "__clear__", window, cx),
        _ => return false,
    }
    true
}

fn has_shelf_plugin(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    shell.follow_plugins(window, cx);
    match shell.plugins.host.as_ref() {
        Some(host) if !host.read(cx).plugins.is_empty() => {
            let host = host.read(cx);
            host.plugins.iter().any(|p| {
                p.enabled
                    && p.failure.is_none()
                    && p.manifest.block("shelf").is_some()
                    && flea::ui_logic_plugin_settings::store::enabled(
                        &shell.launch.settings.data,
                        &p.manifest.id,
                        p.enabled,
                    )
            })
        }
        _ => shell.declared_menu_plugins("shelf").next().is_some(),
    }
}

// Pane.qml showOriginal: the cursor must sit on a link, else the listing says so.
fn show_original(shell: &mut Shell, cx: &mut Context<Shell>) {
    let side = shell.focus_side;
    let link = shell.panes[side].as_ref().and_then(|host| {
        let row = host.pane.held.row(host.pane.cursor)?;
        row.link.as_ref()?;
        Some(crate::navigation::history::join(
            host.pane.path(),
            &row.name,
        ))
    });
    match link {
        Some(link) => original::request(shell, side, link, cx),
        None => shell.menu_explain(shell.locale.catalog.tr("menu.original.needs_link"), cx),
    }
}

// Adds a single selected/cursor folder row when focused on one, otherwise adds the current pane folder.
fn add_favourite(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let side = shell.focus_side;
    let Some(host) = shell.panes[side].as_ref() else {
        return;
    };
    if host.recent.on
        || flea::ui_logic_picker_portal::is_recent(host.pane.place())
        || !host.nav.is_folder(&host.pane)
    {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        return;
    }
    let single_row = match host.selected.as_slice() {
        [] if host.pane.held.total > 0 && host.row_shown(host.pane.cursor) => {
            Some(host.pane.cursor)
        }
        [one] if host.row_shown(*one) => Some(*one),
        _ => None,
    };
    let folder = match single_row {
        Some(index) => match host.pane.held.row(index) {
            Some(row) if row.dir => {
                let base = host.search.owner.session.base_of(host.pane.path());
                crate::navigation::history::join(base, &row.name)
            }
            Some(_) => host.pane.path().to_owned(),
            None => {
                let is_cursor = index == host.pane.cursor;
                if !(is_cursor && shell.open_unloaded_cursor(side, "addFavourite", window, cx)) {
                    shell
                        .menu_explain(shell.locale.catalog.tr("menu.refusal.favourite_unread"), cx);
                }
                return;
            }
        },
        None => host.pane.path().to_owned(),
    };
    if folder.is_empty() {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        return;
    }
    shell.add_favourite(&folder, window, cx);
}

fn has_visible_target(shell: &mut Shell, side: usize, cx: &mut Context<Shell>) -> bool {
    let Some(host) = shell.panes[side].as_ref() else {
        return false;
    };
    if host.pane.held.total == 0 {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        return false;
    }
    if !host.row_shown(host.pane.cursor) {
        shell.menu_explain(shell.locale.catalog.tr("filter.row_hidden"), cx);
        return false;
    }
    true
}

fn open_row_flyout(
    shell: &mut Shell,
    action: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let side = shell.focus_side;
    if !has_visible_target(shell, side, cx) {
        return;
    }
    let row = shell.panes[side]
        .as_ref()
        .is_some_and(|host| host.pane.held.row(host.pane.cursor).is_some());
    if row {
        shell.open_flyout(action, window, cx);
    } else if !shell.open_unloaded_cursor(side, action, window, cx) {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
    }
}

/// Captures the focused selection/cursor without drawing a menu and validates the action through the menu rules.
fn run_menu_action(
    shell: &mut Shell,
    listing_action: &'static str,
    action: &'static str,
    leaf: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let side = shell.focus_side;
    if shell.menu_taken(window, cx) {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        return;
    }
    if !has_visible_target(shell, side, cx) {
        return;
    }
    let loaded = shell.panes[side]
        .as_ref()
        .is_some_and(|host| host.pane.held.row(host.pane.cursor).is_some());
    if !loaded {
        if !shell.open_unloaded_cursor(side, listing_action, window, cx) {
            shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        }
        return;
    }
    shell.menu_keyboard_open(window, cx);
    if shell.menu.captured.is_none() {
        shell.menu_explain(shell.locale.catalog.tr("menu.refusal.unavailable"), cx);
        return;
    }
    shell.menu.from_sheet = true;
    shell.menu.presentation.cancel();
    shell.menu.menu.borrow_mut().close();
    shell.keyboard.context = Keys::Listing;
    shell.menu.pending = Some((action.into(), leaf.into()));
    shell.activate_menu(window, cx);
}

#[cfg(test)]
#[path = "expose_commands_e2e_tests.rs"]
mod expose_commands_e2e_tests;
#[cfg(test)]
#[path = "expose_commands_flyout_tests.rs"]
mod expose_commands_flyout_tests;
#[cfg(test)]
#[path = "expose_commands_guard_tests.rs"]
mod expose_commands_guard_tests;
#[cfg(test)]
#[path = "expose_commands_tests.rs"]
mod expose_commands_tests;
#[cfg(test)]
#[path = "expose_commands_unloaded_tests.rs"]
mod expose_commands_unloaded_tests;
#[cfg(test)]
#[path = "expose_commands_zip_tests.rs"]
mod expose_commands_zip_tests;
