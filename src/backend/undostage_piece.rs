// Document parsing, piece rebasing, and buffered output helpers for undostage.rs.
use super::undoscan::Record;
use super::{ITEM_DEPTH, STEP_DEPTH};
use crate::backend::undo::{Entry, Step};
use crate::backend::undocodec::{
    decode_pairs, decode_replay_step, decode_step, entry, get, replay_step, step, stored_redo,
    VERSION,
};
use crate::backend::undorebase::{rebase_replay_step, rebase_step, RebaseMap};
use crate::backend::undoshare::{ClaimOrder, Doc, StoredRedo};
use crate::jsondoc::{parse, render_at, Json};
use std::fmt::Write;
use std::ops::Range;

// What one parse of the file says: a document, a file only a newer writer can own, or garbage.
pub(crate) enum Read {
    Doc(Doc),
    Newer,
    Malformed,
}

// Sample input: {"v":3,"gen":1,"undo":[],"redo":[]}
pub(crate) fn read(text: &str) -> Read {
    #[cfg(test)]
    crate::backend::undoprobe::decode();
    let Ok(root) = parse(text) else {
        return Read::Malformed;
    };
    let Some(pairs) = root.as_object() else {
        return Read::Malformed;
    };
    if pairs
        .iter()
        .any(|(key, _)| !["v", "gen", "jobGen", "undo", "redo"].contains(&key.as_str()))
    {
        return Read::Malformed;
    }
    match get(pairs, "v") {
        Some(Json::Num(literal)) if literal.parse::<u64>().is_ok_and(|v| v > VERSION as u64) => {
            return Read::Newer;
        }
        // v1 files predate the barrier kind and v2 the merge kinds; both still read, anything else is foreign.
        Some(Json::Num(literal))
            if literal == "1" || literal == "2" || literal == &VERSION.to_string() => {}
        _ => return Read::Malformed,
    }
    match decode_pairs(pairs) {
        Some(doc) => Read::Doc(doc),
        None => Read::Malformed,
    }
}

pub(super) fn rendered(value: &Json, depth: usize) -> String {
    let text = render_at(value, depth);
    #[cfg(test)]
    crate::backend::undoprobe::rendered(text.len());
    text
}

pub(super) enum Body {
    // Bytes of the text the document was read from.
    Kept(Range<usize>),
    Made(String),
}

// One undo or redo record as it reads inside the document, and the manifest nonces it names.
pub(super) struct Piece {
    pub(super) body: Body,
    pub(super) nonces: Vec<u64>,
    pub(super) order: Option<ClaimOrder>,
}

fn nonces<'a>(steps: impl IntoIterator<Item = &'a Step>) -> Vec<u64> {
    steps
        .into_iter()
        .filter_map(|step| match step {
            Step::Copied { manifest_nonce, .. } => *manifest_nonce,
            _ => None,
        })
        .collect()
}

pub(super) fn undo_piece(record: &Entry, order: Option<ClaimOrder>) -> Piece {
    Piece {
        body: Body::Made(rendered(&entry(record), ITEM_DEPTH)),
        nonces: nonces(&record.steps),
        order,
    }
}

pub(super) fn redo_piece(stored: &StoredRedo) -> Piece {
    let nonces = match stored {
        StoredRedo::Ok(replay) => nonces(replay.steps()),
        StoredRedo::Err(_) => Vec::new(),
    };
    Piece {
        body: Body::Made(rendered(&stored_redo(stored), ITEM_DEPTH)),
        nonces,
        order: None,
    }
}

pub(super) fn rebased_undo(value: &Json, map: &RebaseMap) -> Option<Option<Json>> {
    let mut moved = decode_step(value)?;
    let before = moved.clone();
    rebase_step(&mut moved, &mut |identity| map.moved(identity));
    Some((moved != before).then(|| step(&moved)))
}

pub(super) fn kept_piece(record: Record) -> Piece {
    Piece {
        body: Body::Kept(record.at),
        nonces: record.nonces,
        order: None,
    }
}

pub(super) fn rebased_redo(value: &Json, map: &mut RebaseMap) -> Option<Option<Json>> {
    if map.list_update_failed() {
        return Some(None);
    }
    let mut saved = decode_replay_step(value)?;
    let before = saved.clone();
    if rebase_replay_step(
        &mut saved.0,
        saved.1.as_mut(),
        saved.2.as_mut(),
        saved.3.as_mut(),
        map,
    )
    .is_err()
    {
        return Some(None);
    }
    Some((saved != before).then(|| replay_step(&saved)))
}

// Only steps that changed are rendered again; untouched bytes and records are copied straight from the input text.
pub(super) fn piece_of(
    text: &str,
    record: Record,
    mut rebased: impl FnMut(&Json) -> Option<Option<Json>>,
) -> Option<Piece> {
    if record.hits.is_empty() {
        return Some(Piece {
            body: Body::Kept(record.at),
            nonces: record.nonces,
            order: None,
        });
    }
    let mut out: Option<String> = None;
    let mut from = record.at.start;
    for hit in record.hits {
        let Some(changed) = rebased(&parse(&text[hit.clone()]).ok()?)? else {
            continue;
        };
        let buf = out.get_or_insert_with(|| String::with_capacity(record.at.len()));
        buf.push_str(&text[from..hit.start]);
        buf.push_str(&rendered(&changed, STEP_DEPTH));
        from = hit.end;
    }
    let body = match out {
        Some(mut buf) => {
            buf.push_str(&text[from..record.at.end]);
            Body::Made(buf)
        }
        None => Body::Kept(record.at),
    };
    Some(Piece {
        body,
        nonces: record.nonces,
        order: None,
    })
}

// Counts the bytes write_document would write without building them.
pub(super) struct Tally(pub(super) usize);

impl Write for Tally {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 += text.len();
        Ok(())
    }
}

// The document on its way to the file; the first error stops every later write and is kept for the caller.
pub(super) struct Filed<'a> {
    pub(super) file: std::io::BufWriter<&'a mut std::fs::File>,
    pub(super) failed: Option<std::io::Error>,
}

impl Write for Filed<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.failed.is_some() {
            return Err(std::fmt::Error);
        }
        #[cfg(test)]
        crate::backend::undoprobe::wrote(text.len());
        std::io::Write::write_all(&mut self.file, text.as_bytes()).map_err(|error| {
            self.failed = Some(error);
            std::fmt::Error
        })
    }
}
