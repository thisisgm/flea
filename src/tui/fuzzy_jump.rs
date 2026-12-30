//! Fuzzy Jump: a query that moves the cursor between matching names while every row and mark stays in place.
//! Go to folder is `jump.rs`; this shares its keys, and its matching is the window's own `ui_logic_listing_filter::jump`.
use super::{
    editor::Editor,
    input::Key,
    keymap::Map,
    model::Model,
    wire::{number, text, word, Wire},
};
use crate::jsondoc::Json;
use flea::ui_logic_listing_filter::{fuzzy_jump, next_match, position_of, prev_match, Matcher};
use std::io;

#[derive(Default)]
pub struct FuzzyJump {
    // The query on the line, or the one Enter kept standing; empty when no jump is up.
    query: String,
    // The latest request, and an answer naming any other is dropped.
    id: usize,
    waiting: bool,
    // The answer still out moves the cursor: a typed query's does, a re-listed folder's does not.
    moves: bool,
    // An answer came while a list was out and was left unread, so the jump asks again if that list never lands.
    refused: bool,
    // Matching listing rows in ascending order; only the held rows' own until the answer lands.
    rows: Vec<usize>,
}
impl FuzzyJump {
    pub fn query(&self) -> &str {
        &self.query
    }
    /// A cursor move is still on its way, so no action may land on the row it leaves.
    pub fn holds(&self) -> bool {
        self.waiting && self.moves
    }
    pub fn matches(&self, row: usize) -> bool {
        self.rows.binary_search(&row).is_ok()
    }
    // The id only grows, so an answer to a query dropped here can never land on a later one.
    fn clear(&mut self) {
        self.query.clear();
        self.rows.clear();
        self.waiting = false;
        self.moves = false;
        self.refused = false;
    }
}

fn typing(m: &Model) -> bool {
    m.editor.as_ref().is_some_and(|editor| editor.kind == "jump")
}

/// Enter kept the query: the listing has its keys back, n and N cycle, and Escape clears.
pub fn standing(m: &Model) -> bool {
    !m.fuzzy_jump.query.is_empty() && !typing(m)
}

/// Opens the line on the standing query. Find results and Trash keep their own rows, so neither takes a jump.
pub fn open(m: &mut Model, w: &mut Wire) -> io::Result<()> {
    if !m.search.is_empty() || m.prompts.trash.is_some() {
        return Ok(());
    }
    if !m.filter.is_empty() {
        m.apply_filter(String::new(), w)?;
    }
    m.editor = Some(Editor::new("jump", m.fuzzy_jump.query.clone(), m.path.clone()));
    Ok(())
}

/// Drops the query, its highlights and its line. The cursor and the marks stay where they are.
pub fn close(m: &mut Model) {
    m.fuzzy_jump.clear();
    if typing(m) {
        m.editor = None;
    }
}

pub fn change(m: &mut Model, query: String, w: &mut Wire) -> io::Result<()> {
    m.fuzzy_jump.query = query;
    m.fuzzy_jump.moves = true;
    ask(m, w)
}

fn ask(m: &mut Model, w: &mut Wire) -> io::Result<()> {
    if m.fuzzy_jump.query.is_empty() {
        m.fuzzy_jump.clear();
        return Ok(());
    }
    // The held rows light up at once, by the same rule the backend applies to the whole listing.
    let held = m.rows.iter().map(|(&row, entry)| (row, entry.name.as_str()));
    m.fuzzy_jump.rows = fuzzy_jump(&m.fuzzy_jump.query, held).unwrap_or_default().rows;
    m.fuzzy_jump.waiting = true;
    m.fuzzy_jump.refused = false;
    m.fuzzy_jump.id = m.fuzzy_jump.id.wrapping_add(1);
    w.send(vec![
        ("c", word("fuzzyjump")),
        ("query", word(&m.fuzzy_jump.query)),
        ("id", number(m.fuzzy_jump.id)),
    ])
}

/// After every listed reply: another folder ends the jump, and the same folder renumbered asks again.
pub fn listed(m: &mut Model, same: bool, w: &mut Wire) -> io::Result<()> {
    if !same {
        close(m);
        return Ok(());
    }
    ask(m, w)
}

/// After every reply: a list that failed or went with its folder sends no listed line, so an answer refused for it is asked again.
pub fn settle(m: &mut Model, w: &mut Wire) -> io::Result<()> {
    if m.fuzzy_jump.refused && m.pending.is_none() {
        return ask(m, w);
    }
    Ok(())
}

// A row or an index on the wire; a negative, fractional or non-finite number names none rather than row 0.
fn index(value: &Json) -> Option<usize> {
    let number = value.as_f64()?;
    (number >= 0.0 && number.fract() == 0.0).then_some(number as usize)
}

// Sample input: {"t":"fuzzyjumped","id":7,"query":"rdm","n":1300,"rows":[0,2,940],"best":1,"ms":0.01,"listing":1}.
pub fn receive(m: &mut Model, value: &Json, w: &mut Wire) -> io::Result<()> {
    let jump = &mut m.fuzzy_jump;
    let named = |field: &str| value.get(field).and_then(index);
    if !jump.waiting || named("id") != Some(jump.id) || text(value, "query") != jump.query {
        return Ok(());
    }
    // The list out puts its own saved cursor back when it lands, so a move made now would be undone.
    if m.pending.is_some() {
        jump.refused = true;
        return Ok(());
    }
    // A folder's listed line carries no listing stamp, so an answer in one is judged by its id and navigation alone.
    if w.listing.is_some() && named("listing") != w.listing {
        return Ok(());
    }
    let rows = value.get("rows").and_then(Json::as_array).unwrap_or(&[]);
    let total = m.total;
    let held = |row: &Json| index(row).filter(|&row| row < total);
    // Best counts places in the answer as sent, so it is read before any row is dropped.
    let best = named("best").and_then(|at| rows.get(at)).and_then(held);
    jump.rows = rows.iter().filter_map(held).collect();
    jump.waiting = false;
    let moves = std::mem::take(&mut jump.moves);
    match best {
        Some(row) if moves => land(m, row, w),
        _ => Ok(()),
    }
}

// The cursor's own move: it spends a re-sort's anchor and a re-list's restore, so neither pulls the cursor back.
fn land(m: &mut Model, row: usize, w: &mut Wire) -> io::Result<()> {
    m.sort_anchor = None;
    m.restore_path = None;
    if m.cursor != row {
        m.clear_key_arm();
    }
    m.cursor = row;
    m.window(w)
}

/// The next or previous match from the cursor, wrapping at either end.
pub fn step(m: &mut Model, forward: bool, w: &mut Wire) -> io::Result<()> {
    if m.fuzzy_jump.waiting || m.pending.is_some() {
        return Ok(());
    }
    let next = if forward { next_match } else { prev_match };
    match next(&m.fuzzy_jump.rows, Some(m.cursor)) {
        Some((row, _)) => land(m, row, w),
        None => Ok(()),
    }
}

/// The match key a standing jump takes before the listing's own binding; a pending key sequence keeps its next key.
pub fn cycle_when(
    m: &Model,
    key: &Key,
    map: &Map,
    armed: &str,
    is_standing: bool,
) -> Option<String> {
    if !is_standing || armed.starts_with("prefix:") {
        return None;
    }
    // A terminal may name Shift+n by its unshifted letter; the pair is one key, so it steps back like N.
    let shifted = (key.mods == "shift" && key.text == "n").then(|| Key::character('N', ""));
    let action = map.in_context(shifted.as_ref().unwrap_or(key), &m.preset, "jump");
    matches!(action.as_str(), "nextJumpMatch" | "prevJumpMatch").then_some(action)
}

pub fn cycle(m: &Model, key: &Key, map: &Map, armed: &str) -> Option<String> {
    cycle_when(m, key, map, armed, standing(m))
}

/// "3 / 14", the cursor's place among the matches, 0 between them; empty until the whole folder has answered.
pub fn counter(m: &Model) -> String {
    let jump = &m.fuzzy_jump;
    if jump.query.is_empty() || jump.waiting {
        return String::new();
    }
    let at = position_of(&jump.rows, Some(m.cursor)).map_or(0, |at| at + 1);
    let count = |n: usize| m.i18n.locale().format_count(n as i64);
    m.i18n.tr_args("jump.count", &[&count(at), &count(jump.rows.len())])
}

/// A drawn name with each stretch the query matched in `mark`; `full` is the name before it was cut to its column.
pub fn label(full: &str, drawn: &str, query: &str, mark: &str, reset: &str) -> String {
    let runs = Matcher::new(query).and_then(|mut matcher| match matcher.exact(full) {
        Some(run) => Some(vec![run]),
        None => matcher.close(full).map(|close| close.runs),
    });
    // The cut's own ellipsis is no part of the name, so nothing past the shared letters is marked.
    let kept = full.chars().zip(drawn.chars()).take_while(|(a, b)| a == b).count();
    let runs = runs.unwrap_or_default();
    let marked = |at: usize| at < kept && runs.iter().any(|run| (run.start..run.start + run.len).contains(&at));
    let mut out = String::with_capacity(drawn.len());
    let mut open = false;
    for (at, c) in drawn.chars().enumerate() {
        if marked(at) != open {
            open = !open;
            out.push_str(if open { mark } else { reset });
        }
        out.push(c);
    }
    if open {
        out.push_str(reset);
    }
    out
}

#[cfg(test)]
#[path = "fuzzy_jump_tests.rs"]
mod tests;
