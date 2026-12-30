// A document staged for the file: a record nothing changed keeps its bytes, so a write renders only what is new.
use super::undocodec::{decode_entry, decode_pairs, decode_redo, decode_replay_step, decode_step, entry, get, replay_step, step, stored_redo, VERSION};
use super::undorebase::{rebase_step, RebaseMap};
use super::undoshare::{ClaimOrder, Doc, StoredRedo};
use crate::backend::redo::Replay;
use crate::backend::undo::{Entry, Step};
use crate::jsondoc::{parse, render_at, Json, INDENT};
use std::fmt::Write;
use std::ops::Range;

#[path = "undoscan.rs"]
mod undoscan;
use undoscan::{scan, Record};

// An array item sits two levels in: the document object, then its undo or redo array.
const ITEM_DEPTH: usize = 2;
// A record's step sits two further: the record object, then its steps array.
const STEP_DEPTH: usize = 4;
// Separators and small records gather here; a record past it goes to the file from where it lies.
const WRITE_BUFFER: usize = 64 * 1024;

// What one parse of the file says: a document, a file only a newer writer can own, or garbage.
pub(crate) enum Read {
    Doc(Doc),
    Newer,
    Malformed,
}

// Sample input: {"v":3,"gen":1,"undo":[],"redo":[]}
pub(crate) fn read(text: &str) -> Read {
    #[cfg(test)]
    super::undoprobe::decode();
    let Ok(root) = parse(text) else { return Read::Malformed };
    let Some(pairs) = root.as_object() else { return Read::Malformed };
    if pairs.iter().any(|(key, _)| !["v", "gen", "jobGen", "undo", "redo"].contains(&key.as_str())) {
        return Read::Malformed;
    }
    match get(pairs, "v") {
        Some(Json::Num(literal)) if literal.parse::<u64>().is_ok_and(|v| v > VERSION as u64) => return Read::Newer,
        // v1 files predate the barrier kind and v2 the merge kinds; both still read, anything else is foreign.
        Some(Json::Num(literal)) if literal == "1" || literal == "2" || literal == &VERSION.to_string() => {}
        _ => return Read::Malformed,
    }
    match decode_pairs(pairs) {
        Some(doc) => Read::Doc(doc),
        None => Read::Malformed,
    }
}

fn rendered(value: &Json, depth: usize) -> String {
    let text = render_at(value, depth);
    #[cfg(test)]
    super::undoprobe::rendered(text.len());
    text
}

enum Body {
    // Bytes of the text the document was read from.
    Kept(Range<usize>),
    Made(String),
}

// One undo or redo record as it reads inside the document, and the manifest nonces it names.
struct Piece {
    body: Body,
    nonces: Vec<u64>,
    order: Option<ClaimOrder>,
}

fn nonces<'a>(steps: impl IntoIterator<Item = &'a Step>) -> Vec<u64> {
    steps.into_iter().filter_map(|step| match step {
        Step::Copied { manifest_nonce, .. } => *manifest_nonce,
        _ => None,
    }).collect()
}

fn undo_piece(record: &Entry, order: Option<ClaimOrder>) -> Piece {
    Piece { body: Body::Made(rendered(&entry(record), ITEM_DEPTH)), nonces: nonces(&record.steps), order }
}

fn redo_piece(stored: &StoredRedo) -> Piece {
    let nonces = match stored {
        StoredRedo::Ok(replay) => nonces(replay.steps()),
        StoredRedo::Err(_) => Vec::new(),
    };
    Piece { body: Body::Made(rendered(&stored_redo(stored), ITEM_DEPTH)), nonces, order: None }
}

fn rebased_undo(value: &Json, map: &RebaseMap) -> Option<Json> {
    let mut moved = decode_step(value)?;
    rebase_step(&mut moved, &mut |identity| map.moved(identity));
    map.refresh(&mut moved);
    Some(step(&moved))
}

fn rebased_redo(value: &Json, map: &RebaseMap) -> Option<Json> {
    let mut one = Replay::from_steps(String::new(), vec![decode_replay_step(value)?]);
    one.rebase_with(&mut |identity| map.moved(identity), &mut |identity| map.item(identity));
    one.steps_data().1.first().map(replay_step)
}

// Only the steps that name a moved item are read and rendered again; the bytes between them are copied.
fn piece_of(text: &str, record: Record, map: &RebaseMap, rebased: fn(&Json, &RebaseMap) -> Option<Json>) -> Option<Piece> {
    if record.hits.is_empty() {
        return Some(Piece { body: Body::Kept(record.at), nonces: record.nonces, order: None });
    }
    let mut out = String::with_capacity(record.at.len());
    let mut from = record.at.start;
    for hit in record.hits {
        out.push_str(&text[from..hit.start]);
        out.push_str(&rendered(&rebased(&parse(&text[hit.clone()]).ok()?, map)?, STEP_DEPTH));
        from = hit.end;
    }
    out.push_str(&text[from..record.at.end]);
    Some(Piece { body: Body::Made(out), nonces: record.nonces, order: None })
}

// The document's generations and its undo and redo records, in file order.
pub(crate) struct Staged {
    pub(crate) push_gen: u64,
    pub(crate) job_gen: u64,
    text: String,
    undo: Vec<Piece>,
    redo: Vec<Piece>,
}

impl Staged {
    pub(crate) fn new(doc: &Doc) -> Staged {
        Staged {
            push_gen: doc.push_gen,
            job_gen: doc.job_gen,
            text: String::new(),
            undo: doc.undo.iter().map(|entry| undo_piece(entry, None)).collect(),
            redo: doc.redo.iter().map(redo_piece).collect(),
        }
    }

    // The document `text` holds with `map` applied, when it is this writer's own; else the text comes back for the full parse.
    pub(crate) fn over(text: String, map: &RebaseMap) -> Result<Staged, String> {
        let pieces = scan(&text, map).and_then(|found| {
            let undo: Option<Vec<_>> = found.undo.into_iter().map(|record| piece_of(&text, record, map, rebased_undo)).collect();
            let redo: Option<Vec<_>> = found.redo.into_iter().map(|record| piece_of(&text, record, map, rebased_redo)).collect();
            Some((found.push_gen, found.job_gen, undo?, redo?))
        });
        match pieces {
            Some((push_gen, job_gen, undo, redo)) => Ok(Staged { push_gen, job_gen, text, undo, redo }),
            None => Err(text),
        }
    }

    fn body<'a>(&'a self, piece: &'a Piece) -> &'a str {
        match &piece.body {
            Body::Kept(at) => &self.text[at.clone()],
            Body::Made(text) => text,
        }
    }

    // The newest entry as a value; Err when its record does not read, which a document that loaded never holds.
    pub(crate) fn newest_undo(&self) -> Result<Option<Entry>, ()> {
        self.undo.last().map(|piece| parse(self.body(piece)).ok().and_then(|value| decode_entry(&value)).ok_or(())).transpose()
    }

    pub(crate) fn newest_redo(&self) -> Result<Option<StoredRedo>, ()> {
        self.redo.last().map(|piece| parse(self.body(piece)).ok().and_then(|value| decode_redo(&value)).ok_or(())).transpose()
    }

    pub(crate) fn drop_newest_undo(&mut self) -> Option<ClaimOrder> {
        self.undo.pop()?.order.filter(|order| order.generation == self.push_gen)
    }

    // Past `most` records the oldest go.
    pub(crate) fn push_undo(&mut self, record: &Entry, most: usize) {
        self.undo.push(undo_piece(record, None));
        self.undo.drain(..self.undo.len().saturating_sub(most));
    }

    pub(crate) fn return_undo(&mut self, record: &Entry, order: ClaimOrder, most: usize) {
        // The newest original entry was claimed first. Its place survives a later claim of the same remainder.
        let age = self.job_gen.wrapping_sub(order.sequence);
        let at = self.undo.iter().rposition(|piece| {
            piece.order.is_none_or(|other| {
                other.generation != order.generation || self.job_gen.wrapping_sub(other.sequence) < age
            })
        }).map_or(0, |at| at + 1);
        self.undo.insert(at, undo_piece(record, Some(order)));
        self.undo.drain(..self.undo.len().saturating_sub(most));
    }

    pub(crate) fn kept_claim(&self, order: ClaimOrder) -> bool {
        self.undo.iter().any(|piece| piece.order == Some(order))
    }

    // Returned claims form a suffix, indexed from the top of the undo stack.
    pub(super) fn claim_sequences(&self) -> impl Iterator<Item = u64> + '_ {
        self.undo.iter().rev().map_while(|piece| {
            piece.order.filter(|order| order.generation == self.push_gen).map(|order| order.sequence)
        })
    }

    pub(super) fn restore_claim_sequences(&mut self, sequences: Vec<u64>) {
        if sequences.len() > crate::backend::undo::DEPTH.min(self.undo.len())
            || sequences.windows(2).any(|pair| self.job_gen.wrapping_sub(pair[0]) <= self.job_gen.wrapping_sub(pair[1]))
        {
            return;
        }
        for (piece, sequence) in self.undo.iter_mut().rev().zip(sequences) {
            piece.order = Some(ClaimOrder { generation: self.push_gen, sequence });
        }
    }

    pub(crate) fn push_redo(&mut self, stored: &StoredRedo, most: usize) {
        self.redo.push(redo_piece(stored));
        self.redo.drain(..self.redo.len().saturating_sub(most));
    }

    pub(crate) fn clear_redo(&mut self) {
        self.redo.clear();
    }

    pub(crate) fn live_nonces(&self) -> std::collections::HashSet<u64> {
        self.undo.iter().chain(&self.redo).flat_map(|piece| piece.nonces.iter().copied()).collect()
    }

    pub(crate) fn len(&self) -> u64 {
        let mut tally = Tally(0);
        self.write_document(&mut tally);
        tally.0 as u64
    }

    // Drops oldest undo then oldest redo until the size fits; the newest record never goes.
    pub(crate) fn trim_to(&mut self, cap: u64) {
        while self.len() > cap {
            if self.undo.len() > 1 {
                self.undo.remove(0);
            } else if !self.redo.is_empty() {
                self.redo.remove(0);
            } else {
                break;
            }
        }
    }

    pub(crate) fn fits(&self, cap: u64) -> bool {
        self.len() <= cap
    }

    // True when a redo record was there to drop.
    pub(crate) fn drop_newest_redo(&mut self) -> bool {
        self.redo.pop().is_some()
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        self.write_document(&mut out);
        out
    }

    pub(crate) fn write_to(&self, file: &mut std::fs::File) -> std::io::Result<()> {
        #[cfg(test)]
        super::undoprobe::render();
        let mut out = Filed { file: std::io::BufWriter::with_capacity(WRITE_BUFFER, file), failed: None };
        self.write_document(&mut out);
        match out.failed {
            Some(error) => Err(error),
            None => std::io::Write::flush(&mut out.file),
        }
    }

    fn write_list(&self, out: &mut impl Write, pieces: &[Piece]) {
        if pieces.is_empty() {
            let _ = out.write_str("[]");
            return;
        }
        let _ = out.write_char('[');
        for (index, piece) in pieces.iter().enumerate() {
            let _ = write!(out, "{}\n{}{}", if index > 0 { "," } else { "" }, INDENT.repeat(ITEM_DEPTH), self.body(piece));
        }
        let _ = write!(out, "\n{}]", INDENT);
    }

    // Renders v, gen, optional jobGen, undo and redo in that order, then one newline.
    fn write_document(&self, out: &mut impl Write) {
        let _ = write!(out, "{{\n{}\"v\": {},\n{}\"gen\": {},\n", INDENT, VERSION, INDENT, self.push_gen);
        if self.job_gen != 0 {
            let _ = writeln!(out, "{}\"jobGen\": {},", INDENT, self.job_gen);
        }
        let _ = write!(out, "{}\"undo\": ", INDENT);
        self.write_list(out, &self.undo);
        let _ = write!(out, ",\n{}\"redo\": ", INDENT);
        self.write_list(out, &self.redo);
        let _ = out.write_str("\n}\n");
    }
}

// Counts the bytes write_document would write without building them.
struct Tally(usize);

impl Write for Tally {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 += text.len();
        Ok(())
    }
}

// The document on its way to the file; the first error stops every later write and is kept for the caller.
struct Filed<'a> {
    file: std::io::BufWriter<&'a mut std::fs::File>,
    failed: Option<std::io::Error>,
}

impl Write for Filed<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        if self.failed.is_some() {
            return Err(std::fmt::Error);
        }
        #[cfg(test)]
        super::undoprobe::wrote(text.len());
        std::io::Write::write_all(&mut self.file, text.as_bytes()).map_err(|error| {
            self.failed = Some(error);
            std::fmt::Error
        })
    }
}
