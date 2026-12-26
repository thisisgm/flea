//! The navigation family: Enter, the folder keys, history and reload on the focused pane, through its navigator.
use super::Order;
use crate::{state::Shell, window::navigate::Step};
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
    // Focus.js: a reload answers from the rail as well as the list.
    let rail_reload = event.context == flea::keys::Context::Rail && event.action == "reload";
    if event.context != flea::keys::Context::Listing && !rail_reload {
        return false;
    }
    let side = shell.focus_side;
    let Some(host) = shell.panes[side].as_ref() else {
        return false;
    };
    let busy = host.pane.busy();
    if event.action == "reload" {
        shell.reload_folder(side, window, cx);
        return true;
    }
    if event.action == "swapPanes" {
        shell.swap_panes(window, cx);
        return true;
    }
    if event.action == "openInOtherPane" {
        shell.open_in_other_pane(window, cx);
        return true;
    }
    // Focus.js pageForward: a symlink drawn as a folder browses in like one.
    let folder = host
        .pane
        .held
        .row(host.pane.cursor)
        .map(|row| flea::ui_logic_picker_portal::directory(row.dir, row.mode, &row.icon));
    if matches!(event.action, "open" | "pageForward")
        && !busy
        && folder.is_some()
        && !host.row_shown(host.pane.cursor)
    {
        let text = shell.locale.catalog.tr("filter.row_hidden");
        shell.panes[side].as_mut().expect("focused pane").status = text.into();
        cx.notify();
        return true;
    }
    let step = match event.action {
        "open"
            if !busy
                && !host.selected.is_empty()
                && host.selected.as_slice() != [host.pane.cursor] =>
        {
            return false
        }
        "open" | "pageForward"
            if !busy
                && folder.is_none()
                && shell.open_unloaded_cursor(side, event.action, window, cx) =>
        {
            return true;
        }
        // Nav.js openCursor: a file row belongs to the opener, and Focus.js sends pageForward on one to the preview.
        "open" | "pageForward" if !busy && folder == Some(false) => return false,
        // Focus.js pageForward: with no loaded row the key is quiet.
        "pageForward" if !busy && folder.is_none() => return true,
        "open" | "pageForward" => Step::OpenCursor,
        "parent" => Step::Up,
        "goHome" if shell.strip.home.starts_with('/') => Step::OpenPlace(shell.strip.home.clone()),
        "goHome" => return true,
        "historyBack" => Step::Back,
        "historyForward" => Step::Forward,
        _ => return false,
    };
    // Shell::step puts a refusal's own sentence in the pane status, so its result is spent here.
    let _ = shell.step(side, step, window, cx);
    true
}
