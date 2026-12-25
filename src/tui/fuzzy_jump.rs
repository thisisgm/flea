//! A jump only moves the cursor. The backend ranks the entire listing, including unloaded rows.
use super::{
    editor::Editor,
    input::Key,
    model::Model,
    wire::{number, text, word, Wire},
};
use crate::jsondoc::Json;
use flea::ui_logic_listing_filter::{keep, next_match, position_of, prev_match};
use std::io;

#[derive(Default)]
pub struct Jump {
    pub query: String,
    id: usize,
    waiting: bool,
    from: Option<usize>,
    rows: Vec<usize>,
}

impl Jump {
    pub fn contains(&self, row: usize) -> bool {
        self.rows.binary_search(&row).is_ok()
    }

    pub fn waiting(&self) -> bool {
        self.waiting
    }
}

pub struct Saved {
    editor: Option<Editor>,
    query: String,
    follow: bool,
}

pub fn save_for_relist(m: &mut Model) -> Option<Saved> {
    let editor = m.editor.take_if(|e| e.kind == "jumpTo");
    let query = editor
        .as_ref()
        .map(|e| e.value.clone())
        .unwrap_or_else(|| m.fuzzy.query.clone());
    if editor.is_none() && query.is_empty() {
        return None;
    }
    let follow = editor.is_some() || m.fuzzy.from.is_some();
    Some(Saved {
        editor,
        query,
        follow,
    })
}

pub fn restore_after_relist(m: &mut Model, saved: Saved, w: &mut Wire) -> io::Result<()> {
    if let Some(editor) = saved.editor {
        m.editor = Some(editor);
    }
    if saved.query.is_empty() {
        return Ok(());
    }
    ask(m, &saved.query, saved.follow, w)
}

pub fn close(m: &mut Model) {
    if m.editor.as_ref().is_some_and(|e| e.kind == "jumpTo") {
        m.editor = None;
    }
    // Never reuse a request id when a query is dismissed and typed again.
    m.fuzzy = Jump {
        id: m.fuzzy.id,
        ..Jump::default()
    };
}

pub fn change(m: &mut Model, query: &str, w: &mut Wire) -> io::Result<()> {
    ask(m, query, true, w)
}

fn ask(m: &mut Model, query: &str, follow: bool, w: &mut Wire) -> io::Result<()> {
    let jump = &mut m.fuzzy;
    jump.query = query.to_owned();
    jump.rows.clear();
    jump.waiting = false;
    jump.from = None;
    if query.is_empty() {
        return Ok(());
    }
    if m.pending.is_some() || m.held {
        jump.from = follow.then_some(m.cursor);
        return Ok(());
    }
    jump.id = jump.id.wrapping_add(1);
    jump.waiting = true;
    jump.from = follow.then_some(m.cursor);
    w.send(vec![
        ("c", word("fuzzyjump")),
        ("query", word(query)),
        ("id", number(jump.id)),
    ])
}

fn exact_index(value: &Json) -> Option<usize> {
    match value {
        Json::Num(raw) if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) => {
            raw.parse::<usize>().ok()
        }
        _ => None,
    }
}

pub fn receive(m: &mut Model, reply: &Json, w: &mut Wire) -> io::Result<()> {
    if !m.fuzzy.waiting
        || m.pending.is_some()
        || m.held
        || m.name_filter.waiting
        || reply.get("id").and_then(exact_index) != Some(m.fuzzy.id)
        || text(reply, "query") != m.fuzzy.query
        || w.listing
            .is_some_and(|id| reply.get("listing").and_then(exact_index) != Some(id))
        || reply.get("n").and_then(exact_index) != Some(m.total)
    {
        return Ok(());
    }
    let filter_shown = if m.filter.is_empty() {
        None
    } else {
        match super::filter::answered(m) {
            Some(shown) => Some(shown),
            None => return Ok(()),
        }
    };
    let raw = reply.get("rows").and_then(Json::as_array).unwrap_or(&[]);
    let best = reply
        .get("best")
        .and_then(exact_index)
        .and_then(|i| raw.get(i))
        .and_then(exact_index)
        .filter(|&r| r < m.total);
    let mut rows: Vec<usize> = raw
        .iter()
        .filter_map(exact_index)
        .filter(|&r| r < m.total)
        .collect();
    rows.sort_unstable();
    rows.dedup();
    m.fuzzy.rows = match filter_shown {
        Some(shown) => keep(&rows, Some(shown)),
        None => rows,
    };
    m.fuzzy.waiting = false;
    // A committed query can finish after the user has already moved on.
    if m.fuzzy.from.take() == Some(m.cursor)
        && let Some(target) = best
            .filter(|&row| m.fuzzy.contains(row))
            .or_else(|| m.fuzzy.rows.first().copied())
    {
        reveal(m, target, w)?;
    }
    Ok(())
}

// While editing, n and N are ordinary filename characters. Enter returns focus to the listing.
pub fn cycle_key(m: &mut Model, key: &Key, w: &mut Wire) -> io::Result<bool> {
    if m.fuzzy.query.is_empty()
        || m.pending.is_some()
        || m.held
        || m.name_filter.waiting
        || m.fuzzy.waiting
    {
        return Ok(false);
    }
    let step = match (key.mods.as_str(), key.text.as_str()) {
        ("", "n") => next_match,
        ("" | "shift", "N") | ("shift", "n") => prev_match,
        _ => return Ok(false),
    };
    if let Some((target, _)) = step(&m.fuzzy.rows, Some(m.cursor)) {
        reveal(m, target, w)?;
    }
    Ok(true)
}

fn reveal(m: &mut Model, target: usize, w: &mut Wire) -> io::Result<()> {
    m.sort_anchor = None;
    m.cursor = target;
    if m.rows.contains_key(&target) && m.visible().contains(&target) {
        return Ok(());
    }
    m.window(w)
}

pub fn counter(m: &Model) -> String {
    if m.fuzzy.query.is_empty() || m.fuzzy.waiting || m.pending.is_some() {
        return String::new();
    }
    let pos = position_of(&m.fuzzy.rows, Some(m.cursor)).map_or(0, |i| i + 1);
    let locale = m.i18n.locale();
    m.prompts.i18n.tr_args(
        "jump.count",
        &[
            &locale.format_count(pos as i64),
            &locale.format_count(m.fuzzy.rows.len() as i64),
        ],
    )
}
