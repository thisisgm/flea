//! Buffered keyboard input and safe replay while a same-folder re-list settles.
use super::{
    editor_kind, is_destructive_action, is_movement_or_selection, resolve_listing_action,
    row_identity, RowIdentity,
};
use crate::tui::{actions, filter, fuzzy_jump, input::Key, keymap::Map, model::Model, wire::Wire};
use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

const MAX_PENDING_KEYS: usize = 64;
const MAX_REPLAY_PER_TURN: usize = 16;
const ARM_TIMEOUT: Duration = Duration::from_millis(1500);

struct QueuedKey {
    key: Key,
    at: Instant,
    target: Option<RowIdentity>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum QueuedJump {
    #[default]
    None,
    Typing {
        nonempty: bool,
    },
    Standing,
}

#[derive(Default)]
pub(in crate::tui) struct Input {
    active: bool,
    keys: VecDeque<QueuedKey>,
    queued_editor: Option<&'static str>,
    queued_prefix: Option<String>,
    queued_jump: QueuedJump,
    before_target: Option<RowIdentity>,
    target_moved: bool,
    locate_pending: bool,
}

impl Input {
    pub(in crate::tui) fn start(&mut self, same_folder: bool) {
        self.start_with(same_folder, None);
    }

    pub(in crate::tui) fn start_with(
        &mut self,
        same_folder: bool,
        before_target: Option<RowIdentity>,
    ) {
        self.active = same_folder;
        self.before_target = same_folder.then_some(before_target).flatten();
        self.target_moved = false;
        self.locate_pending = false;
        if !same_folder {
            self.clear_keys();
        }
    }

    pub(in crate::tui) fn set_locate_pending(&mut self, pending: bool) {
        self.locate_pending = pending;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn clear_keys(&mut self) {
        self.keys.clear();
        self.queued_editor = None;
        self.queued_prefix = None;
        self.queued_jump = QueuedJump::None;
    }
}

fn rows_ready(model: &Model) -> bool {
    model.rows.contains_key(&model.cursor)
        || model.total == 0
        || filter::answered(model).is_some_and(<[usize]>::is_empty)
}

fn waiting_for_relist(model: &Model) -> bool {
    model.pending.is_some()
        || (model.relist.input.locate_pending && model.restore_path.is_some())
        || model.held
        || model.name_filter.waiting
        || !rows_ready(model)
}

fn is_plain_return(key: &Key) -> bool {
    (matches!(key.name.as_str(), "Return" | "Enter") && key.mods.is_empty())
        || key.name == "LineFeed"
}

fn is_editor_escape(key: &Key, preset: &str) -> bool {
    key.name == "Escape"
        || (preset == "yazi"
            && key.mods == "ctrl"
            && matches!(key.name.as_str(), "C" | "BracketLeft"))
}

fn closes_editor(kind: &str, key: &Key, preset: &str) -> bool {
    if is_editor_escape(key, preset) {
        return true;
    }
    if matches!(kind, "search" | "filter")
        && matches!(
            (key.name.as_str(), key.mods.as_str()),
            ("Down", "") | ("Return" | "Enter", "shift")
        )
    {
        return true;
    }
    is_plain_return(key) && matches!(kind, "filter" | "jump" | "path" | "search" | "findPrevious")
}

fn seen_target(model: &Model) -> Option<RowIdentity> {
    if model.pending.is_some() {
        model.relist.input.before_target.clone()
    } else {
        row_identity(model)
    }
}

fn is_plain_text_key(key: &Key) -> bool {
    matches!(key.mods.as_str(), "" | "shift")
        && !key.text.is_empty()
        && !matches!(
            key.name.as_str(),
            "Left"
                | "Right"
                | "Up"
                | "Down"
                | "Home"
                | "End"
                | "Backspace"
                | "Delete"
                | "Return"
                | "Enter"
                | "Escape"
                | "Tab"
                | "LineFeed"
                | "LegacyCtrlH"
        )
}

fn handles_directly(model: &Model, key: &Key, map: &Map, action: &str) -> bool {
    model.choose_pending
        || model.combining.card.is_some()
        || model.converting.card.is_some()
        || model.printing.card.is_some()
        || model.deletion.is_some()
        || (!model.menu && !model.menu_action.is_empty() && model.menu_action != "menu")
        || model.prompts.question.is_some()
        || model.menu
        || model.places.is_open()
        || model.sheet
        || model.prompts.trash.is_some()
        || model.editor.is_some()
        || model.preview_focus
        || model.quicklook
        || matches!(action, "keymapSheet" | "suspend")
        || fuzzy_jump::cycle(model, key, map, &model.key_arm).is_some()
}

pub(in crate::tui) fn buffer_key(model: &mut Model, key: &Key, map: &Map) -> bool {
    if !model.relist.input.active || key.pointer.is_some() {
        return false;
    }
    if model.fuzzy_jump.holds() {
        model.relist.input.clear_keys();
        return false;
    }
    if model.relist.input.keys.is_empty() && !waiting_for_relist(model) {
        model.relist.input.start(false);
        return false;
    }
    let at = (model.relist.clock)();
    let target = seen_target(model);
    if model.relist.input.keys.is_empty()
        && model.relist.input.queued_jump == QueuedJump::None
        && fuzzy_jump::standing(model)
    {
        model.relist.input.queued_jump = QueuedJump::Standing;
    }
    let queued_editor = model.relist.input.queued_editor;
    if let Some(kind) = queued_editor {
        if model.relist.input.keys.len() >= MAX_PENDING_KEYS {
            model.relist.input.start(false);
            model.say_key("pane.busy");
            return true;
        }
        if kind == "jump" {
            if is_editor_escape(key, &model.preset) {
                model.relist.input.queued_editor = None;
                model.relist.input.queued_jump = QueuedJump::None;
            } else if is_plain_return(key) {
                model.relist.input.queued_editor = None;
                model.relist.input.queued_jump = match model.relist.input.queued_jump {
                    QueuedJump::Typing { nonempty: true } => QueuedJump::Standing,
                    _ => QueuedJump::None,
                };
            } else if is_plain_text_key(key) {
                model.relist.input.queued_jump = QueuedJump::Typing { nonempty: true };
            }
        } else if closes_editor(kind, key, &model.preset) {
            model.relist.input.queued_editor = None;
        }
        model.relist.input.keys.push_back(QueuedKey {
            key: key.clone(),
            at,
            target,
        });
        return true;
    }
    let armed = model.relist.input.queued_prefix.as_deref().unwrap_or("");
    let jump_standing = model.relist.input.queued_jump == QueuedJump::Standing;
    let action = resolve_listing_action(model, key, map, armed, jump_standing);
    if key.name == "Escape" || action == "escape" {
        model.relist.input.start(false);
        return false;
    }
    if model.relist.input.keys.is_empty() && handles_directly(model, key, map, &action) {
        return false;
    }
    if model.editor.is_none()
        && (matches!(action.as_str(), "quit" | "quitNoCwd")
            || (action.is_empty() && key.mods.is_empty() && key.text == "q"))
    {
        model.relist.input.start(false);
        return false;
    }
    if model.relist.input.keys.len() >= MAX_PENDING_KEYS {
        model.relist.input.start(false);
        model.say_key("pane.busy");
        return true;
    }
    if action.starts_with("prefix:") {
        model.relist.input.queued_prefix = Some(action);
    } else {
        model.relist.input.queued_prefix = None;
        if let Some(kind) = editor_kind(&action) {
            model.relist.input.queued_editor = Some(kind);
            if kind == "jump" {
                model.relist.input.queued_jump = QueuedJump::Typing {
                    nonempty: !model.fuzzy_jump.query().is_empty(),
                };
            } else if matches!(kind, "filter" | "search") {
                model.relist.input.queued_jump = QueuedJump::None;
            }
        }
    }
    model.relist.input.keys.push_back(QueuedKey {
        key: key.clone(),
        at,
        target,
    });
    true
}

pub(in crate::tui) fn replay_keys(
    model: &mut Model,
    map: &Map,
    wire: &mut Wire,
) -> io::Result<bool> {
    let mut replayed = false;
    let mut steps = 0;
    while steps < MAX_REPLAY_PER_TURN
        && model.relist.input.active
        && model.pending.is_none()
        && model.restore_path.is_none()
        && !model.held
        && (model.editor.is_some()
            || (!model.name_filter.waiting && !model.fuzzy_jump.holds() && rows_ready(model)))
    {
        let Some(queued) = model.relist.input.keys.pop_front() else {
            model.relist.input.start(false);
            break;
        };
        steps += 1;
        if model
            .editor
            .as_ref()
            .is_some_and(|e| e.kind == "rename")
            && is_plain_return(&queued.key)
        {
            // Never commit an unseen queued rename before its editor has painted.
            model.relist.input.start(false);
            return Ok(true);
        }
        if let Some(editor) = model
            .editor
            .as_mut()
            .filter(|e| !e.pending && matches!(e.kind, "filter" | "jump"))
            && is_plain_text_key(&queued.key)
            && model
                .relist
                .input
                .keys
                .front()
                .is_some_and(|next| is_plain_text_key(&next.key))
        {
            editor.update(&queued.key);
            replayed = true;
            continue;
        }
        let mut expected_editor = None;
        if model.editor.is_none() {
            let action = resolve_listing_action(
                model,
                &queued.key,
                map,
                &model.key_arm,
                fuzzy_jump::standing(model),
            );
            let unchanged = !model.relist.input.target_moved
                && queued.target.is_some()
                && queued.target == row_identity(model);
            if is_destructive_action(&action) {
                let is_arm = matches!(action.as_str(), "trashArm" | "cutArm" | "pasteArm");
                let confirming = is_arm
                    && model.key_arm == action
                    && model
                        .trash_armed_at
                        .is_some_and(|at| queued.at.saturating_duration_since(at) < ARM_TIMEOUT);
                if !unchanged || !is_arm || confirming {
                    model.clear_key_arm();
                    model.relist.input.start(false);
                    model.say_key("tui.model.selection_changed_confirm_again");
                    return Ok(true);
                }
            } else if action == "rename" && !unchanged {
                model.clear_key_arm();
                model.relist.input.start(false);
                model.say_key("tui.model.selection_changed_confirm_again");
                return Ok(true);
            }
            expected_editor = editor_kind(&action);
            if is_movement_or_selection(&action) {
                model.relist.input.target_moved = true;
            }
        }
        if let Err(error) = actions::dispatch_key_at(model, &queued.key, queued.at, map, wire) {
            model.fail_io(&error);
            model.relist.input.start(false);
            return Ok(true);
        }
        replayed = true;
        if expected_editor.is_some() && model.editor.is_none() {
            model.relist.input.start(false);
            break;
        }
        if model.quit {
            model.relist.input.start(false);
        }
    }
    Ok(replayed)
}
