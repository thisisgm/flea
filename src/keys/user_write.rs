//! Writes keys.toml for key edits: only edited blocks change, the file is swapped by rename, and a changed file is refused.
use super::{parse, Refusal, Stroke, UserBinding, MAX_BINDINGS, MAX_BYTES, SHARED};
use std::path::{Path, PathBuf};
use toml_edit::ArrayOfTables;

/// keys.toml as a reader saw it, which a write must still find on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Absent,
    Text(String),
}

/// One edit by index into the parsed file: bindings dropped, kept bindings gaining `replaces`, then entries appended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub drop: Vec<usize>,
    pub replace: Vec<(usize, String)>,
    pub add: Vec<NewEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEntry {
    pub stroke: Stroke,
    pub action: String,
    pub replaces: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// The change left the text as it was, so nothing was written and no file was created.
    Unchanged,
    Written,
}

/// Reads keys.toml the way a write compares it: missing is Absent, anything Flea cannot read whole is Unreadable.
pub fn seen(path: &Path) -> Result<Seen, Refusal> {
    match crate::backend::regfile::read_text(path, MAX_BYTES as u64) {
        Ok(text) => Ok(Seen::Text(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Seen::Absent),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => Err(Refusal::Unreadable),
        Err(error) => Err(Refusal::Failed(error.to_string())),
    }
}

/// Applies `change`, planned on `parse` of `seen_then`, only while the file still holds that text; a no-op writes nothing.
pub fn save(path: &Path, seen_then: &Seen, change: &Change) -> Result<Saved, Refusal> {
    let now = seen(path)?;
    if &now != seen_then {
        return Err(Refusal::Changed);
    }
    let before = match &now {
        Seen::Absent => "",
        Seen::Text(text) => text.as_str(),
    };
    let after = apply(before, change)?;
    if after == before {
        return Ok(Saved::Unchanged);
    }
    match now {
        Seen::Absent => create(path, &after)?,
        Seen::Text(_) => crate::userfile::replace_file(path, &after).map_err(Refusal::Failed)?,
    }
    Ok(Saved::Written)
}

/// The new text for `change`: dropped blocks go with their own lines, other bytes stay, new entries go at the end.
pub fn apply(text: &str, change: &Change) -> Result<String, Refusal> {
    let keys = parse(text);
    if keys.problems.iter().any(|problem| problem.line == 0) {
        return Err(Refusal::Unreadable);
    }
    let mut drop = change.drop.clone();
    drop.sort_unstable();
    drop.dedup();
    let replace = &change.replace;
    let stale = |index: &usize| *index >= keys.bindings.len();
    if drop.last().is_some_and(stale)
        || replace.iter().any(|(index, _)| {
            stale(index) || drop.contains(index) || keys.bindings[*index].replaces.is_some()
        })
    {
        return Err(Refusal::Changed);
    }
    if keys.bindings.len() - drop.len() + change.add.len() > MAX_BINDINGS {
        return Err(Refusal::Full);
    }
    let parsed = toml_edit::Document::parse(text).map_err(|_| Refusal::Unreadable)?;
    let line_of = |offset: usize| text[..offset].matches('\n').count() + 1;
    let blocks: Vec<(usize, (usize, usize))> = parsed
        .as_table()
        .iter()
        .filter_map(|(_, item)| item.as_array_of_tables())
        .flat_map(ArrayOfTables::iter)
        .filter_map(|table| Some((table, table.span()?)))
        .map(|(table, header)| (line_of(header.start), block_lines(text, table, header)))
        .collect();
    let span_of = |index: usize| {
        let line = keys.bindings[index].line;
        let found = blocks.iter().find(|(header, _)| *header == line);
        found.map(|(_, span)| *span).ok_or_else(|| {
            Refusal::Failed(format!(
                "keys.toml line {line} has no table header of its own"
            ))
        })
    };
    // Each edit replaces a byte range: a dropped block by nothing, a kept block's end by its new `replaces` line.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for index in &drop {
        let (start, end) = span_of(*index)?;
        edits.push((start, end, String::new()));
    }
    for (index, value) in replace {
        let (_, end) = span_of(*index)?;
        let last = text[..end]
            .trim_end_matches('\n')
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let indent: String = text[last..end]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let newline = if text[..end].ends_with('\n') {
            ""
        } else {
            "\n"
        };
        edits.push((
            end,
            end,
            format!("{newline}{indent}replaces = {}\n", quote(value)?),
        ));
    }
    edits.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, insert) in edits {
        out.push_str(&text[at..start]);
        out.push_str(&insert);
        at = end;
    }
    out.push_str(&text[at..]);
    for entry in &change.add {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&block(entry)?);
    }
    if out.len() > MAX_BYTES {
        return Err(Refusal::Full);
    }
    // The parser that reads the file is the judge: it must find the kept bindings and the new ones, and no new problem.
    let shape = |binding: &UserBinding| {
        let replaces = binding.replaces.clone();
        (
            binding.preset.clone(),
            binding.mods,
            binding.key.clone(),
            binding.action.clone(),
            replaces,
            binding.path.clone(),
        )
    };
    let mut wanted: Vec<_> = (0..keys.bindings.len())
        .filter(|index| drop.binary_search(index).is_err())
        .map(|index| {
            let mut kept = shape(&keys.bindings[index]);
            if let Some((_, value)) = replace.iter().find(|(at, _)| *at == index) {
                kept.4 = Some(value.clone());
            }
            kept
        })
        .collect();
    let added = change.add.iter().map(|entry| {
        let (mods, key) = (entry.stroke.mods, entry.stroke.key.clone());
        (
            "all".to_owned(),
            mods,
            key,
            entry.action.clone(),
            entry.replaces.clone(),
            None,
        )
    });
    wanted.extend(added);
    let back = parse(&out);
    let read_back: Vec<_> = back.bindings.iter().map(shape).collect();
    if back.problems.len() != keys.problems.len()
        || read_back != wanted
        || toml_edit::Document::parse(out.as_str()).is_err()
    {
        return Err(Refusal::Failed(
            "keys.toml would not read back as the edit planned".into(),
        ));
    }
    Ok(out)
}

// A block is its header line through its last value's line; comments around it belong to the file and stay.
fn block_lines(
    text: &str,
    table: &toml_edit::Table,
    header: std::ops::Range<usize>,
) -> (usize, usize) {
    let start = text[..header.start].rfind('\n').map_or(0, |at| at + 1);
    let last = table
        .iter()
        .filter_map(|(_, item)| item.span())
        .map(|span| span.end)
        .fold(header.end, usize::max);
    let end = text[last..]
        .find('\n')
        .map_or(text.len(), |at| last + at + 1);
    (start, end)
}

// Sample output: [[ctrl]] key = "E" action = "openTerminal" replaces = "eject", quoted as the parser reads strings.
fn block(entry: &NewEntry) -> Result<String, Refusal> {
    let mods = entry.stroke.mods;
    let shared = SHARED
        .iter()
        .find(|(_, held)| *held == mods)
        .map(|(table, _)| *table);
    let mut text = match shared {
        Some(table) => format!("[[{table}]]\n"),
        None => format!("[[preset]]\nname = \"all\"\nmods = {}\n", quote(mods)?),
    };
    text.push_str(&format!(
        "key = {}\naction = {}\n",
        quote(&entry.stroke.key)?,
        quote(&entry.action)?
    ));
    if let Some(replaces) = &entry.replaces {
        text.push_str(&format!("replaces = {}\n", quote(replaces)?));
    }
    Ok(text)
}

// A basic string with the four escapes the parser reads; any other control character has no spelling there.
fn quote(value: &str) -> Result<String, Refusal> {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => return Err(Refusal::Chord(super::Chord::Unwritable)),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

// A file nobody has made yet: the whole text in an exclusive temp file, then a link that fails if one appeared since.
fn create(path: &Path, text: &str) -> Result<(), Refusal> {
    let failed = |what: &str, error: std::io::Error| {
        Refusal::Failed(format!("{what} {}: {error}", path.display()))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| failed("could not make the folder for", error))?;
    }
    let tmp = PathBuf::from(format!("{}.{}.tmp", path.display(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    crate::userfile::create_file(&tmp, text).map_err(Refusal::Failed)?;
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(Refusal::Changed),
        Err(error) => Err(failed("could not create", error)),
    }
}

#[cfg(test)]
#[path = "user_write_tests.rs"]
mod tests;
