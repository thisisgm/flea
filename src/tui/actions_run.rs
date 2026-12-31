use super::*;
use crate::tui;

// The copy keys and followLink, which read the cursor row or its folder: a guarded contents view and a busy search refuse them alike.
fn copies_a_path(action: &str) -> bool {
    matches!(
        action,
        "copyPath"
            | "copyUri"
            | "copydirpath"
            | "copyDirUri"
            | "copyName"
            | "copyStem"
            | "copyRelative"
            | "copyQuoted"
            | "followLink"
    )
}

pub(in crate::tui) fn act(m: &mut Model, action: &str, w: &mut Wire) -> io::Result<()> {
    act_with_proof(m, action, None, w)
}

pub(in crate::tui) fn act_from_menu(
    m: &mut Model,
    action: &str,
    proof: Option<&tui::relist::ArmTargets>,
    w: &mut Wire,
) -> io::Result<()> {
    act_with_proof(m, action, proof, w)
}

fn act_with_proof(
    m: &mut Model,
    action: &str,
    menu_proof: Option<&tui::relist::ArmTargets>,
    w: &mut Wire,
) -> io::Result<()> {
    if action == "print" && tui::contents::holding(m) {
        return tui::print::open(m, w, false);
    }
    if find_holds(m, action) {
        return Ok(());
    }
    if !m.menu_action.is_empty()
        && m.menu_action != "menu"
        && !matches!(action, "quit" | "quitNoCwd" | "escape")
    {
        return Ok(());
    }
    if (m.pending.is_some() || m.held || m.name_filter.waiting || m.fuzzy_jump.holds())
        && !matches!(
            action,
            "quit" | "quitNoCwd" | "escape" | "keymapSheet" | "suspend"
        )
    {
        return Ok(());
    }
    if tui::contents::guarded(m)
        && (copies_a_path(action)
            || matches!(
                action,
                "open"
                    | "pageForward"
                    | "duplicate"
                    | "copy"
                    | "cut"
                    | "trash"
                    | "trashArm"
                    | "deletePermanently"
                    | "rename"
                    | "preview"
                    | "reveal"
                    | "editFile"
                    | "menu"
                    | "properties"
                    | "factsToggle"
                    | "toggleSelect"
                    | "selectNext"
                    | "selectAll"
                    | "invertSelection"
            ))
    {
        m.fail_key("search.contents.identity");
        return Ok(());
    }
    if m.searching
        && (copies_a_path(action)
            || matches!(
                action,
                "paste"
                    | "movePaste"
                    | "duplicate"
                    | "trash"
                    | "trashArm"
                    | "deletePermanently"
                    | "rename"
                    | "copy"
                    | "cut"
                    | "pasteLink"
                    | "pasteAbsoluteLink"
                    | "pasteHardLink"
            ))
    {
        m.fail_key("tui.operation.search_busy");
        return Ok(());
    }
    if !m.rows.contains_key(&m.cursor)
        && matches!(
            action,
            "open"
                | "duplicate"
                | "copy"
                | "cut"
                | "trash"
                | "trashArm"
                | "deletePermanently"
                | "rename"
                | "preview"
                | "reveal"
                | "toggleSelect"
                | "editFile"
                | "copyPath"
                | "copyUri"
                | "copyName"
                | "copyStem"
                | "copyRelative"
                | "copyQuoted"
                | "followLink"
        )
    {
        return Ok(());
    }
    if !m.relist.input.can_act_on_rows_with_proof(m, action, menu_proof) {
        return Ok(());
    }
    if tui::relist::is_movement_or_selection(action) {
        m.relist.input.clear_missed_pointer_target();
    }
    // A cursor move spends a re-sort's anchor, so neither its late reply nor a gap press pulls the cursor back.
    if matches!(
        action,
        "cursorDown"
            | "cursorUp"
            | "extendDown"
            | "extendUp"
            | "pageDown"
            | "pageUp"
            | "halfPageDown"
            | "halfPageUp"
            | "selectNext"
            | "first"
            | "cursorFirst"
            | "last"
            | "cursorLast"
    ) {
        m.sort_anchor = None;
    }
    if tui::parity17::act(m, action, w)? {
        return Ok(());
    }
    match action {
        "print" => tui::print::open(m, w, false)?,
        "convert" => tui::convert::open(m, w, false)?,
        "combine" => tui::combine::open(m, w, false)?,
        "cursorDown" => m.move_by(1, false, w)?,
        "cursorUp" => m.move_by(-1, false, w)?,
        "extendDown" => m.move_by(1, true, w)?,
        "extendUp" => m.move_by(-1, true, w)?,
        "pageDown" => m.move_by(m.file_capacity() as isize, false, w)?,
        "pageUp" => m.move_by(-(m.file_capacity() as isize), false, w)?,
        "halfPageDown" => m.move_by((m.file_capacity() / 2).max(1) as isize, false, w)?,
        "halfPageUp" => m.move_by(-((m.file_capacity() / 2).max(1) as isize), false, w)?,
        "first" | "cursorFirst" => {
            m.cursor = if m.filter.is_empty() {
                0
            } else {
                m.shown().first().copied().unwrap_or(m.cursor)
            };
            m.window(w)?;
        }
        "last" | "cursorLast" => {
            m.cursor = if m.filter.is_empty() {
                m.total.saturating_sub(1)
            } else {
                m.shown().last().copied().unwrap_or(m.cursor)
            };
            m.window(w)?;
        }
        "parent" => {
            if let Some(p) = m.path.parent().map(|p| p.to_path_buf()) {
                navigate(m, p, w)?;
            }
        }
        "historyBack" => history(m, false, w)?,
        "historyForward" => history(m, true, w)?,
        "open" | "pageForward" => {
            // A chooser hands no file to another application: Right and l on a file choose it, as Return does.
            let file = m.rows.get(&m.cursor).is_some_and(|r| !r.folder());
            if m.choosing && (file || action == "open" && !m.selected.is_empty()) {
                if m.pending_clipboard || m.searching {
                    m.fail_key("tui.actions.wait_for_the_selection_to_settle_before_choosing");
                    return Ok(());
                }
                m.choose_count = m.selected.len().max(1);
                m.choose_pending = true;
                w.send(vec![("c", word("paths")), ("rows", m.indices())])?;
                return Ok(());
            }
            if let Some(path) = m.current_path() {
                if m.rows.get(&m.cursor).is_some_and(|r| r.folder()) {
                    navigate(m, path, w)?;
                } else {
                    tui::launch::open(m, path)?;
                }
            }
        }
        "toggleSelect" => {
            if m.rows.contains_key(&m.cursor) {
                if m.selected.remove(&m.cursor) {
                    m.unmark_row(m.cursor);
                } else {
                    let painted = m.relist.input.cursor_is_painted(m);
                    m.selected.insert(m.cursor);
                    m.mark_row(m.cursor, painted);
                }
            }
        }
        "selectNext" => {
            if m.rows.contains_key(&m.cursor) {
                if m.selected.remove(&m.cursor) {
                    m.unmark_row(m.cursor);
                } else {
                    let painted = m.relist.input.cursor_is_painted(m);
                    m.selected.insert(m.cursor);
                    m.mark_row(m.cursor, painted);
                }
            }
            m.move_by(1, false, w)?;
        }
        "clearSelection" => {
            m.selected.clear();
            m.relist.input.clear_marks_paint();
        }
        "invertSelection" => {
            let rows = if m.filter.is_empty() {
                (0..m.total).collect()
            } else {
                m.shown()
            };
            m.selected = rows
                .into_iter()
                .filter(|i| !m.selected.contains(i))
                .collect();
            m.relist.input.mark_bulk_selection(m.selected.is_empty());
        }
        "selectAll" => {
            m.selected = if m.filter.is_empty() {
                (0..m.total).collect()
            } else {
                m.shown().into_iter().collect()
            };
            m.relist.input.mark_bulk_selection(m.selected.is_empty());
        }
        "toggleHidden" => {
            m.hidden = !m.hidden;
            save("hidden", Json::Bool(m.hidden), m);
            m.open(m.path.clone(), w)?;
        }
        "pathBar" => {
            m.editor = Some(Editor::new("path", String::new(), m.path.clone()));
            m.completion = m.completer.request("", &m.path, None);
            tui::jump::open(m, w)?;
        }
        "jumpTo" => tui::fuzzy_jump::open(m, w)?,
        "nextJumpMatch" => tui::fuzzy_jump::step(m, true, w)?,
        "prevJumpMatch" => tui::fuzzy_jump::step(m, false, w)?,
        "filter" => {
            tui::fuzzy_jump::close(m);
            m.editor = Some(Editor::new("filter", m.filter.clone(), m.path.clone()));
        }
        "search" | "searchContents" => {
            tui::fuzzy_jump::close(m);
            m.find.mode = action == "searchContents";
            if m.find.mode {
                m.find.session.scope = flea::ui_logic_file_search::Scope::Folder;
            }
            let folder = m.search_from.clone().unwrap_or_else(|| m.path.clone());
            m.editor = Some(Editor::new("search", String::new(), folder));
        }
        "reload" => m.refresh(w)?,
        "goHome" | "goConfig" | "goDownloads" => {
            let home = std::env::var_os("HOME")
                .map(flea::bytename::exact)
                .filter(|p| p.is_absolute());
            if let Some(home) = home {
                let path = match action {
                    "goConfig" => home.join(".config"),
                    "goDownloads" => home.join("Downloads"),
                    _ => home,
                };
                navigate(m, path, w)?;
            } else {
                m.fail_key("tui.actions.no_home_folder_is_configured");
            }
        }
        _ => return super::effects::run(m, action, w),
    }
    m.remember_selection();
    Ok(())
}
