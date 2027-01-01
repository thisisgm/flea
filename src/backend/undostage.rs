// A document staged for the file: a record nothing changed keeps its bytes, so a write renders only what is new.
use super::undocodec::{decode_entry, decode_redo, VERSION};
use super::undorebase::RebaseMap;
use super::undoshare::{ClaimOrder, Doc, StoredRedo};
use crate::backend::undo::Entry;
use crate::jsondoc::{parse, INDENT};
use std::fmt::Write;

#[path = "undoscan.rs"]
mod undoscan;
use undoscan::scan;
#[path = "undostage_piece.rs"]
mod piece;
use piece::{
    kept_piece, piece_of, rebased_redo, rebased_undo, redo_piece, undo_piece, Body, Filed, Piece,
    Tally,
};
pub(crate) use piece::{read, Read};

// An array item sits two levels in: the document object, then its undo or redo array.
const ITEM_DEPTH: usize = 2;
// A record's step sits two further: the record object, then its steps array.
const STEP_DEPTH: usize = 4;
// Separators and small records gather here; a record past it goes to the file from where it lies.
const WRITE_BUFFER: usize = 64 * 1024;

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
            undo: doc
                .undo
                .iter()
                .map(|entry| undo_piece(entry, None))
                .collect(),
            redo: doc.redo.iter().map(redo_piece).collect(),
        }
    }

    // The document `text` holds with `map` applied, when it is this writer's own; else the text comes back for the full parse.
    pub(crate) fn over(text: String, map: &mut RebaseMap) -> Result<Staged, String> {
        let pieces = scan(&text, map).and_then(|found| {
            let undo: Option<Vec<_>> = found
                .undo
                .into_iter()
                .map(|record| piece_of(&text, record, |value| rebased_undo(value, map)))
                .collect();
            let mut redo = Vec::with_capacity(found.redo.len());
            for record in found.redo.into_iter().rev() {
                if map.list_update_failed() || map.skips_redo() {
                    redo.push(kept_piece(record));
                } else {
                    redo.push(piece_of(&text, record, |value| rebased_redo(value, map))?);
                }
            }
            redo.reverse();
            Some((found.push_gen, found.job_gen, undo?, redo))
        });
        match pieces {
            Some((push_gen, job_gen, undo, redo)) => Ok(Staged {
                push_gen,
                job_gen,
                text,
                undo,
                redo,
            }),
            None => {
                map.reset_walk();
                Err(text)
            }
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
        self.undo
            .last()
            .map(|piece| {
                parse(self.body(piece))
                    .ok()
                    .and_then(|value| decode_entry(&value))
                    .ok_or(())
            })
            .transpose()
    }

    pub(crate) fn newest_redo(&self) -> Result<Option<StoredRedo>, ()> {
        self.redo
            .last()
            .map(|piece| {
                parse(self.body(piece))
                    .ok()
                    .and_then(|value| decode_redo(&value))
                    .ok_or(())
            })
            .transpose()
    }

    pub(crate) fn drop_newest_undo(&mut self) -> Option<ClaimOrder> {
        self.undo
            .pop()?
            .order
            .filter(|order| order.generation == self.push_gen)
    }

    // Past `most` records the oldest go.
    pub(crate) fn push_undo(&mut self, record: &Entry, most: usize) {
        self.undo.push(undo_piece(record, None));
        self.undo.drain(..self.undo.len().saturating_sub(most));
    }

    pub(crate) fn return_undo(&mut self, record: &Entry, order: ClaimOrder, most: usize) {
        // The newest original entry was claimed first. Its place survives a later claim of the same remainder.
        let age = self.job_gen.wrapping_sub(order.sequence);
        let at = self
            .undo
            .iter()
            .rposition(|piece| {
                piece.order.is_none_or(|other| {
                    other.generation != order.generation
                        || self.job_gen.wrapping_sub(other.sequence) < age
                })
            })
            .map_or(0, |at| at + 1);
        self.undo.insert(at, undo_piece(record, Some(order)));
        self.undo.drain(..self.undo.len().saturating_sub(most));
    }

    pub(crate) fn kept_claim(&self, order: ClaimOrder) -> bool {
        self.undo.iter().any(|piece| piece.order == Some(order))
    }

    // Returned claims form a suffix, indexed from the top of the undo stack.
    pub(super) fn claim_sequences(&self) -> impl Iterator<Item = u64> + '_ {
        self.undo.iter().rev().map_while(|piece| {
            piece
                .order
                .filter(|order| order.generation == self.push_gen)
                .map(|order| order.sequence)
        })
    }

    pub(super) fn restore_claim_sequences(&mut self, sequences: Vec<u64>) {
        if sequences.len() > crate::backend::undo::DEPTH.min(self.undo.len())
            || sequences.windows(2).any(|pair| {
                self.job_gen.wrapping_sub(pair[0]) <= self.job_gen.wrapping_sub(pair[1])
            })
        {
            return;
        }
        for (piece, sequence) in self.undo.iter_mut().rev().zip(sequences) {
            piece.order = Some(ClaimOrder {
                generation: self.push_gen,
                sequence,
            });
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
        self.undo
            .iter()
            .chain(&self.redo)
            .flat_map(|piece| piece.nonces.iter().copied())
            .collect()
    }

    pub(crate) fn redo_nonces(&self) -> impl Iterator<Item = u64> + '_ {
        self.redo
            .iter()
            .flat_map(|piece| piece.nonces.iter().copied())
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
        let mut out = Filed {
            file: std::io::BufWriter::with_capacity(WRITE_BUFFER, file),
            failed: None,
        };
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
            let _ = write!(
                out,
                "{}\n{}{}",
                if index > 0 { "," } else { "" },
                INDENT.repeat(ITEM_DEPTH),
                self.body(piece)
            );
        }
        let _ = write!(out, "\n{}]", INDENT);
    }

    // Renders v, gen, optional jobGen, undo and redo in that order, then one newline.
    fn write_document(&self, out: &mut impl Write) {
        let _ = write!(
            out,
            "{{\n{}\"v\": {},\n{}\"gen\": {},\n",
            INDENT, VERSION, INDENT, self.push_gen
        );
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
