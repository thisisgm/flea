use flea::bytename::ExactText as _;
use super::{
    editor::Editor,
    input::Key,
    keymap::Map,
    model::{Model, NavigationBefore, Tab},
    wire::{word, Wire},
};
use crate::jsondoc::Json;
use std::{io, path::PathBuf};

#[path = "actions_pointer.rs"]
mod pointer;
use pointer::pointer_key;
#[path = "actions_effects.rs"]
mod effects;
#[path = "actions_navigation.rs"]
mod navigation;
#[path = "actions_run.rs"]
mod run;
use navigation::{history, push_tab, tab, tab_full};
pub(super) use navigation::{navigate, other_tabs};
pub(super) use run::{act, act_from_menu};

pub fn key(model: &mut Model, key: &Key, map: &Map, wire: &mut Wire) -> io::Result<()> {
    super::editor_input::enter_once::cancel(model, key);
    if super::relist::buffer_key(model, key, map) {
        return Ok(());
    }
    dispatch_key(model, key, map, wire)
}

pub(super) fn dispatch_key(
    model: &mut Model,
    key: &Key,
    map: &Map,
    wire: &mut Wire,
) -> io::Result<()> {
    let at = (model.relist.clock)();
    dispatch_key_at(model, key, at, map, wire)
}

pub(super) fn dispatch_key_at(
    model: &mut Model,
    key: &Key,
    at: std::time::Instant,
    map: &Map,
    wire: &mut Wire,
) -> io::Result<()> {
    let raw_key = key;
    let action_key = if model.editor.is_none() {
        key.for_action()
    } else {
        std::borrow::Cow::Borrowed(key)
    };
    let key = action_key.as_ref();
    let legacy_return = (key.name == "LineFeed").then(|| Key::named("Return", ""));
    let legacy_backspace = (key.name == "LegacyCtrlH").then(|| Key::named("Backspace", ""));
    let key = legacy_return.as_ref().or(legacy_backspace.as_ref()).unwrap_or(key);
    let armed = std::mem::take(&mut model.key_arm);
    let armed_targets = model.key_arm_targets.take();
    super::editor_input::enter_once::cancel(model, key);
    if model.choose_pending {
        if matches!(
            map.action(key, &model.preset).as_str(),
            "escape" | "quit" | "quitNoCwd"
        ) {
            model.choose_pending = false;
            model.chosen = None;
            model.quit = true;
        }
        return Ok(());
    }
    if model.combining.card.is_some() {
        return super::combine::key(model, key, wire);
    }
    if model.converting.card.is_some() {
        return super::convert::key(model, key, wire);
    }
    if model.printing.card.is_some() {
        return super::print::key(model, key, wire);
    }
    if model.deletion.is_some() {
        return super::render::cards::delete_key(model, key, wire);
    }
    if !model.menu && !model.menu_action.is_empty() && model.menu_action != "menu" {
        let action = map.action(key, &model.preset);
        return if matches!(action.as_str(), "escape" | "quit") {
            act(model, &action, wire)
        } else {
            Ok(())
        };
    }
    if model.prompts.question.is_some() {
        return super::prompts::answer(model, key, wire);
    }
    if model.menu {
        return super::render::menu_run::key(model, key, map, wire);
    }
    if model.places.is_open() {
        return super::places::key(model, key, map, wire, &armed);
    }
    if model.sheet {
        return super::render::cards::sheet_key(model, key, map, &armed);
    }
    if super::trashview::refuses(model, key, map, &armed, wire)? {
        return Ok(());
    }
    if let Some(pointer) = &key.pointer {
        return pointer_key(model, key, pointer, map, wire);
    }
    if model.editor.is_some() {
        return super::editor_input::edit(model, key, wire);
    }
    if super::contents::holding(model) && map.action(key, &model.preset) == "print" {
        return super::print::open(model, wire, false);
    }
    if find_holds(model, &map.action(key, &model.preset)) {
        return Ok(());
    }
    if key.name == "P" && key.mods == "alt" {
        model.preview_visible = !model.preview_visible;
        model.preview_focus = false;
        model.clear_key_arm();
        model.clear_painted();
        save_preview_column(model);
        return Ok(());
    }
    if key.name == "Space" && key.mods == "ctrl" {
        super::preview::load(model, true);
        return Ok(());
    }
    // Leaving Trash empties the listing before its re-list arrives, so a key in between hands the keys back too.
    super::layout::release_preview_focus(model);
    if model.preview_focus || model.quicklook {
        let context = if model.pdf.is_some() {
            "pdf"
        } else if model.player.is_some() {
            "media"
        } else {
            "preview"
        };
        let action = map.in_context(key, &model.preset, context);
        if super::look::key(model, key, &action, wire)?
            || super::model3d::key(model, key, &action, wire)?
        {
            return Ok(());
        }
        if matches!(action.as_str(), "tabNext" | "tabPrevious") {
            return act(model, &action, wire);
        }
        if let Some(quit) = super::preview_keys::quit(model, key, map, &action) {
            return act(model, &quit, wire);
        }
        if action == "escape" || action == "focusPreview" {
            model.preview_focus = false;
            super::look::close(model);
            if let Some(pdf) = &mut model.pdf
                && pdf.control >= 5 {
                    pdf.control = 0;
                }
            return Ok(());
        }
        if let Some(pdf) = &mut model.pdf {
            let controls = if model.quicklook { 6 } else { 5 };
            match action.as_str() {
                "focusNext" | "focusPrevious" => {
                    pdf.control = if action == "focusPrevious" {
                        (pdf.control + controls - 1) % controls
                    } else {
                        (pdf.control + 1) % controls
                    }
                }
                "seekBack" => pdf.turn(-1),
                "seekForward" | "pageForward" => pdf.turn(1),
                "cursorUp" => pdf.scroll(-1),
                "cursorDown" => pdf.scroll(1),
                "zoomOut" => pdf.zoom(-1),
                "zoomIn" => pdf.zoom(1),
                "expand" => model.quicklook = true,
                "open" | "preview" => match pdf.control {
                    0 => pdf.turn(-1),
                    1 => pdf.turn(1),
                    2 => pdf.zoom(-1),
                    3 => pdf.zoom(1),
                    4 => model.quicklook = true,
                    5 => {
                        pdf.control = 0;
                        super::look::close(model);
                        model.preview_focus = false;
                    }
                    _ => {}
                },
                _ => {}
            }
        } else if let Some(player) = &mut model.player {
            match action.as_str() {
                "focusNext" | "focusPrevious" => player.control = 1 - player.control,
                "preview" | "playPause" => player.toggle()?,
                "open" => {
                    if player.control == 0 {
                        player.toggle()?;
                    }
                }
                "seekBack" => {
                    if player.control == 1 {
                        player.seek(-5)?;
                    }
                }
                "seekForward" | "pageForward" if player.control == 1 => {
                    player.seek(5)?;
                }
                _ => {}
            }
        } else {
            return super::preview_keys::text(model, key, map, &armed, &action, wire);
        }
        return Ok(());
    }
    if raw_key.name == "Paste" {
        return Ok(());
    }
    let mut action = super::relist::resolve_listing_action(
        model,
        raw_key,
        map,
        &armed,
        super::fuzzy_jump::standing(model),
    );
    if armed.starts_with("prefix:") && action.is_empty() {
        if key.name != "Escape" {
            model.fail_key("tui.actions.no_action_for_that_key_sequence");
        }
        return Ok(());
    }
    if action.starts_with("prefix:") {
        model.key_arm = action;
        return Ok(());
    }
    // An empty folder has nothing to trash, so d arms no prompt that no second key could answer.
    if action == "trashArm" && model.total == 0 {
        return Ok(());
    }
    // Issue 133: every trash key refuses on a mount gio cannot trash, before d arms and before the backend fails.
    if matches!(action.as_str(), "trash" | "trashArm") && !super::mounts::trashable(&model.path) {
        model.fail_text(super::mounts::no_trash_text(
            &model.hints.delete_permanently,
        ));
        return Ok(());
    }
    if matches!(
        action.as_str(),
        "copyArm" | "cutArm" | "pasteArm" | "cursorFirstArm" | "trashArm"
    ) {
        if model.pending.is_some()
            || model.held
            || model.name_filter.waiting
            || model.fuzzy_jump.holds()
            || !model.relist.input.can_arm_direct(model, &action)
        {
            return Ok(());
        }
        const ARM_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);
        let current_targets = (action != "cursorFirstArm")
            .then(|| super::relist::arm_targets(model, &action))
            .flatten();
        let targets_match = action == "cursorFirstArm"
            || armed_targets
                .as_ref()
                .zip(current_targets.as_ref())
                .is_some_and(|(before, now)| super::relist::arm_targets_match(before, now));
        let expired = model
            .trash_armed_at
            .is_none_or(|armed_at| at.saturating_duration_since(armed_at) >= ARM_TIMEOUT);
        if armed != action || expired || !targets_match {
            model.trash_armed_at = Some(at);
            model.key_arm_targets = current_targets;
            if action == "trashArm" {
                let arm = if key.text.is_empty() {
                    key.name.as_str()
                } else {
                    key.text.as_str()
                };
                model.say_text(super::prompts::trash_arm_text(model, arm));
            }
            model.key_arm = action;
            return Ok(());
        }
        action = match action.as_str() {
            "copyArm" => "copy",
            "cutArm" => "cut",
            "pasteArm" => "paste",
            "cursorFirstArm" => "cursorFirst",
            _ => "trash",
        }
        .into();
    }
    if action.is_empty() {
        if !key.mods.is_empty() {
            return Ok(());
        }
        match key.text.as_str() {
            "q" => model.quit = true,
            "H" if matches!(model.preset.as_str(), "default" | "vim") => {
                history(model, false, wire)?
            }
            "L" if matches!(model.preset.as_str(), "default" | "vim") => {
                history(model, true, wire)?
            }
            _ => {}
        }
        return Ok(());
    }
    act(model, &action, wire)
}
pub(super) fn save(key: &str, value: Json, m: &mut Model) {
    let saved = match m.store.as_ref() {
        Some(store) => store.update(&Json::Obj(vec![(key.into(), value)])),
        None => return,
    };
    if let Err(e) = saved {
        m.fail_text(super::words::args(
            "tui.actions.save_settings",
            vec![e.to_string().into()],
        ));
    }
}
fn save_preview_column(m: &mut Model) {
    save(
        "preview",
        Json::Obj(vec![("column".into(), Json::Bool(m.preview_visible))]),
        m,
    );
}
// A held frame has a presentation path, but only navigation, query editing and cancellation may act on it.
fn find_holds(m: &Model, action: &str) -> bool {
    super::contents::holding(m)
        && !matches!(
            action,
            "search"
                | "searchContents"
                | "escape"
                | "quit"
                | "quitNoCwd"
                | "parent"
                | "historyBack"
                | "historyForward"
                | "goHome"
                | "goConfig"
                | "goDownloads"
                | "sidebar"
                | "tabNext"
                | "tabPrevious"
        )
}
pub(super) fn send_find(
    m: &Model,
    ask: &super::contents::Query,
    folder: &std::path::Path,
    count: usize,
    wire: &mut Wire,
) -> io::Result<()> {
    use flea::ui_logic_file_search::Request;
    if ask.contents {
        super::contents::send(
            wire,
            Request::Contents {
                path: ask.root.exact_text().into_owned(),
                query: ask.query.clone(),
                hidden: m.hidden,
                r#gen: ask.r#gen as u64,
                count,
            },
        )
    } else {
        super::contents::send(
            wire,
            Request::Open {
                scope: ask.root.exact_text().into_owned(),
                folder: folder.exact_text().into_owned(),
                hidden: m.hidden,
            },
        )?;
        super::contents::send(
            wire,
            Request::Query {
                query: ask.query.clone(),
                r#gen: ask.r#gen as u64,
                count,
                sizes: 0,
            },
        )
    }
}
