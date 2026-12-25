//! A jump only moves the cursor. The backend ranks the entire listing, including unloaded rows.
use super::{
    input::Key,
    model::Model,
    wire::{count, number, text, word, Wire},
};
use crate::jsondoc::Json;
use flea::ui_logic_listing_filter::{keep, next_match, position_of, prev_match};
use std::io;

#[derive(Default)]
pub struct Jump {
    pub query: String,
    id: usize,
    from: Option<usize>,
    rows: Vec<usize>,
}

impl Jump {
    pub fn contains(&self, row: usize) -> bool {
        self.rows.binary_search(&row).is_ok()
    }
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
    let jump = &mut m.fuzzy;
    jump.query = query.to_owned();
    jump.rows.clear();
    jump.from = None;
    if query.is_empty() {
        return Ok(());
    }
    jump.id = jump.id.wrapping_add(1);
    jump.from = Some(m.cursor);
    w.send(vec![
        ("c", word("fuzzyjump")),
        ("query", word(query)),
        ("id", number(jump.id)),
    ])
}

pub fn receive(m: &mut Model, reply: &Json, w: &mut Wire) -> io::Result<()> {
    if m.fuzzy.from.is_none()
        || count(reply, "id") != m.fuzzy.id
        || text(reply, "query") != m.fuzzy.query
        || w.listing.is_some_and(|id| count(reply, "listing") != id)
        || count(reply, "n") != m.total
    {
        return Ok(());
    }
    let rows: Vec<_> = reply
        .get("rows")
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .filter_map(Json::as_f64)
        .map(|n| n as usize)
        .filter(|&r| r < m.total)
        .collect();
    let best = reply
        .get("best")
        .and_then(Json::as_f64)
        .and_then(|i| rows.get(i as usize))
        .copied();
    m.fuzzy.rows = match super::filter::answered(m) {
        Some(shown) => keep(&rows, Some(shown)),
        None => rows,
    };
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
    if m.fuzzy.query.is_empty() || !matches!(key.mods.as_str(), "" | "shift") {
        return Ok(false);
    }
    let step = match key.text.as_str() {
        "n" => next_match,
        "N" => prev_match,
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
    if m.fuzzy.query.is_empty() || m.fuzzy.from.is_some() {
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
