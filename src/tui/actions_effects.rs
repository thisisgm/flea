use super::*;
use crate::tui;

pub(super) fn run(m: &mut Model, action: &str, w: &mut Wire) -> io::Result<()> {
    match action {
        "editFile" => {
            if m.rows.get(&m.cursor).is_some_and(|r| !r.folder()) {
                m.edit_file = m.current_path();
            } else {
                m.fail_key("tui.external_editor.only_a_regular_file_can_be_edited");
            }
        }
        "rename" => {
            if m.selected.len() > 1 {
                m.action_id = m.action_id.wrapping_add(1).max(1);
                m.menu_action = "bulkSnapshot".into();
                m.menu_count = m.selected.len();
                w.send(vec![
                    ("c", word("menuaction")),
                    ("op", word("snapshot")),
                    ("id", tui::wire::number(m.action_id)),
                    ("rows", m.indices()),
                ])?;
            } else if let Some((index, row)) = m.single_row() {
                m.cursor = index;
                m.window(w)?;
                m.editor = Some(Editor::rename(
                    row.shown().into_owned(),
                    m.row_path(&row),
                    row.directory,
                )?);
            } else {
                m.fail_key("tui.actions.selected_item_is_unavailable_select_it_again_to_rename");
            }
        }
        "newFolder" => {
            m.editor = Some(Editor::named(
                "mkdir",
                m.prompts.i18n.tr("prompt.newFolder"),
                m.path.clone(),
            ))
        }
        "copy" | "cut" => {
            if m.pending_clipboard || m.parity17.copy_text.is_some() || m.taildrop_target.is_some()
            {
                return Ok(());
            }
            m.cut = action == "cut";
            m.pending_clipboard = true;
            m.parity17.copy_id = m.parity17.copy_id.wrapping_add(1).max(1);
            m.parity17.copy_listing = w.listing;
            w.send(vec![
                ("c", word("paths")),
                ("rows", m.indices()),
                ("hold", Json::Bool(true)),
                ("id", tui::wire::number(m.parity17.copy_id)),
            ])?;
        }
        "clearClipboard" => {
            m.clipboard.clear();
            m.parity17.copied.clear();
            m.cut = false;
            m.discard_clipboard |= m.pending_clipboard;
            m.say_key("tui.actions.clipboard_cleared");
        }
        "paste" | "movePaste" => tui::prompts::paste(m, action, w)?,
        "trash" | "trashArm" => tui::prompts::trash(m, w)?,
        "openTrash" => tui::trashview::open(m, w)?,
        "undo" | "redo" => w.send(vec![("c", word(action))])?,
        "deletePermanently" => {
            m.action_id = m.action_id.wrapping_add(1).max(1);
            m.menu_action = "deleteSnapshot".into();
            m.deletion = Some(tui::model::Deletion::default());
            m.delete_marks.clear();
            let indices: Vec<usize> = if m.selected.is_empty() {
                vec![m.cursor]
            } else {
                m.selected.iter().copied().collect()
            };
            for index in indices {
                if let Some(row) = m.selected_rows.get(&index).or_else(|| m.rows.get(&index)) {
                    m.delete_marks.insert(m.row_path(row), row.clone());
                }
            }
            w.send(vec![
                ("c", word("menuaction")),
                ("op", word("snapshot")),
                ("id", tui::wire::number(m.action_id)),
                ("rows", m.indices()),
            ])?;
        }
        "duplicate" => {
            if let Some((_, row)) = m.single_row() {
                let path = m.row_path(&row);
                w.send(vec![
                    ("c", word("duplicate")),
                    ("path", word(&path.exact_text())),
                ])?;
            } else {
                m.fail_key("tui.actions.select_one_available_item_to_duplicate");
            }
        }
        "newFile" => {
            m.action_id = m.action_id.wrapping_add(1).max(1);
            m.editor = Some(Editor::named(
                "newfile",
                m.prompts.i18n.tr("prompt.newFile"),
                m.path.clone(),
            ));
        }
        "detailNext" => tui::detail::cycle(m),
        "sortNext" | "sortReverse" | "sortName" | "sortNameReverse" | "sortDate"
        | "sortDateReverse" | "sortSize" | "sortSizeReverse" | "sortBirth" | "sortBirthReverse"
        | "sortExtension" | "sortRandom" => {
            tui::sort_actions::act(m, action, w)?;
        }
        "tabNew" => {
            if tab_full(m) {
                return Ok(());
            }
            push_tab(m, m.path.clone(), w)?;
        }
        "openTab" => {
            if tab_full(m) {
                return Ok(());
            }
            match m
                .current_path()
                .filter(|_| m.rows.get(&m.cursor).is_some_and(|r| r.folder()))
            {
                Some(path) => push_tab(m, path, w)?,
                None => m.say_key("tui.actions.only_a_folder_opens_in_a_new_tab"),
            }
        }
        "openTerminal" | "windowNew" => tui::terminal::launch(m, action == "windowNew")?,
        "openAgent" => tui::launch::agent(m)?,
        "tabClose" => {
            if m.tabs.len() == 1 {
                m.quit = true;
            } else {
                m.navigation_before = Some(super::NavigationBefore {
                    back: m.back.clone(),
                    forward: m.forward.clone(),
                    tab: m.tab,
                    tabs: Some(m.tabs.clone()),
                    tab_change: true,
                });
                m.tabs.remove(m.tab);
                m.tab = m.tab.min(m.tabs.len() - 1);
                m.restore_cursor = Some(m.tabs[m.tab].cursor);
                m.back = m.tabs[m.tab].back.clone();
                m.forward = m.tabs[m.tab].forward.clone();
                let p = m.tabs[m.tab].path.clone();
                m.open(p, w)?;
            }
        }
        "preview" => {
            m.quicklook = true;
            tui::preview::load(m, true);
        }
        "togglePreview" => {
            m.preview_visible = !m.preview_visible;
            m.preview_focus = false;
            m.clear_key_arm();
            m.clear_painted();
            save_preview_column(m);
        }
        "loadPreview" => tui::preview::load(m, true),
        "focusPreview" | "focusNext" => m.preview_focus = tui::layout::preview_focusable(m),
        "tabNext" => return tab(m, (m.tab + 1) % m.tabs.len(), w),
        "tabPrevious" => return tab(m, (m.tab + m.tabs.len() - 1) % m.tabs.len(), w),
        // { and } move the current tab one place, clamping at either end; it stays current and nothing re-lists.
        "tabMoveLeft" | "tabMoveRight" => {
            if m.tabs.len() > 1 {
                let from = m.tab;
                let to = (from as isize + if action == "tabMoveRight" { 1 } else { -1 })
                    .clamp(0, m.tabs.len() as isize - 1) as usize;
                if to != from {
                    let tab = m.tabs.remove(from);
                    m.tabs.insert(to, tab);
                    m.tab = to;
                }
            }
        }
        "menu" => tui::render::menu_run::open(m, w)?,
        "sidebar" => tui::places::open(m),
        "keymapSheet" => {
            m.properties = None;
            m.sheet = true;
            m.sheet_top = 0;
            tui::render::cards::probe(&m.rounded);
        }
        "properties" | "factsToggle" => {
            if m.selected.len() > 1 {
                m.fail_key("tui.actions.properties_requires_one_selected_item");
            } else if m.current_path().is_some() {
                m.action_id = m.action_id.wrapping_add(1).max(1);
                m.sheet = true;
                m.sheet_top = 0;
                m.properties = Some(vec![(String::new(), m.i18n.tr("properties.loading"))]);
                tui::render::cards::probe(&m.rounded);
                w.send(vec![
                    ("c", word("menuaction")),
                    ("op", word("snapshot")),
                    ("id", tui::wire::number(m.action_id)),
                    ("rows", m.indices()),
                ])?;
            }
        }
        "reveal" => {
            if !m.search.is_empty() {
                m.restore_path = m.current_path();
                if let Some(p) = m
                    .current_path()
                    .and_then(|p| p.parent().map(|v| v.to_path_buf()))
                {
                    navigate(m, p, w)?;
                }
            }
        }
        "escape" => {
            if tui::combine::cancel(m, w)? {
                return Ok(());
            }
            if tui::convert::cancel(m, w)? {
                return Ok(());
            }
            if tui::print::cancel(m, w)? {
                return Ok(());
            }
            if let Some(batch) = &mut m.bulk {
                batch.cancelled = true;
                return Ok(());
            }
            if matches!(m.menu_action.as_str(), "deleteRunning" | "deleteCancelling") {
                if m.menu_action == "deleteRunning" {
                    m.menu_action = "deleteCancelling".into();
                    w.send(vec![
                        ("c", word("menuaction")),
                        ("op", word("close")),
                        ("id", tui::wire::number(m.action_id)),
                    ])?;
                }
                return Ok(());
            }
            m.menu_action.clear();
            m.restore_selection.clear();
            m.restore_marks.clear();
            m.delete_marks.clear();
            if m.taildrop_target.take().is_some() {
                m.message.clear();
            }
            if !m.error.is_empty() {
                m.dismiss_error();
            } else if tui::fuzzy_jump::standing(m) {
                tui::fuzzy_jump::close(m);
            } else if !m.filter.is_empty() {
                m.apply_filter(String::new(), w)?;
            } else if m.searching {
                tui::contents::cancel(m, w)?;
            } else if !m.search.is_empty() {
                let path = m.search_from.clone().unwrap_or_else(|| m.path.clone());
                m.open(path, w)?;
            } else if m.active_operation() > 0 {
                w.send(vec![
                    ("c", word("transfercancel")),
                    ("id", tui::wire::number(m.active_operation())),
                ])?;
            } else {
                m.selected.clear();
                m.relist.input.clear_marks_paint();
            }
        }
        "quit" => m.quit = true,
        "quitNoCwd" => {
            m.no_cwd = true;
            m.quit = true;
        }
        _ if action.starts_with("tab")
            && action.len() == 4
            && matches!(action.as_bytes()[3], b'1'..=b'9') =>
        {
            return tab(m, (action.as_bytes()[3] - b'1') as usize, w);
        }
        _ => m.fail_text(tui::parity::refusal_text(action)),
    }
    m.remember_selection();
    Ok(())
}
