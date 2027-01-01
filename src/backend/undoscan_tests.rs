// The scan against the full parse, and every journal operation against a reference that parses and renders the whole file.
use super::scan;
use crate::backend::redo::Replay;
use crate::backend::undocodec::proptests::{entry, identity as any_identity, step as any_step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare::{Doc, StoredRedo};
use crate::backend::undostage::Staged;
use crate::error::FleaError;
use crate::jsondoc::render;
use proptest::prelude::*;
use std::path::PathBuf;

// The redo cap undoshare.rs keeps.
const MAX_REDOS: usize = 50;
// A small identity space, so moves collide and chain.
const INODES: u64 = 4;
const LENGTHS: u64 = 2;
const FILES: usize = 3;

fn full(doc: &Doc) -> String {
    render(&encode(doc))
}

fn accepted(text: &str) -> bool {
    scan(text, &RebaseMap::unmoved()).is_some()
}

// The text of any document the writer can make.
fn any_text() -> impl Strategy<Value = String> {
    let saved = (
        any_step(),
        proptest::option::of(any_identity()),
        proptest::option::of(any_identity()),
        proptest::option::of(any_identity()),
    )
        .prop_map(|(step, input, parent, folder)| {
            (
                step,
                input,
                parent.map(|id| (PathBuf::from("/p \"q\"\u{1}"), id)),
                folder,
            )
        });
    // A record with no refusal holds its steps.
    let redo = (
        proptest::collection::vec(saved, 0..3),
        proptest::option::of(any::<String>()),
    );
    (
        proptest::collection::vec(entry(), 0..4),
        proptest::collection::vec(redo, 0..3),
        any::<u64>(),
        prop_oneof![Just(0), any::<u64>()],
    )
        .prop_map(|(undo, redo, push_gen, job_gen)| {
            let redo = redo
                .into_iter()
                .map(|(steps, refused)| match refused {
                    None => StoredRedo::Ok(Replay::from_steps("redo".into(), steps)),
                    Some(path) => StoredRedo::Err(FleaError {
                        where_: "redo".into(),
                        path,
                        msg: "no \\ way\n".into(),
                    }),
                })
                .collect();
            full(&Doc {
                undo,
                redo,
                push_gen,
                job_gen,
            })
        })
}

// Damage a file can carry: a cut, a changed character, and a line lost, doubled or moved into another's place.
fn damaged(text: &str, kind: u8, at: usize, with: char) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (char_at, line_at) = (at % chars.len(), at % lines.len());
    match kind {
        0 => chars[..char_at].iter().collect(),
        1 => chars
            .iter()
            .enumerate()
            .map(|(n, c)| if n == char_at { with } else { *c })
            .collect(),
        2 => {
            lines.remove(line_at);
            lines.concat()
        }
        3 => {
            lines.insert(line_at, lines[line_at]);
            lines.concat()
        }
        4 => {
            let other = (at / 7) % lines.len();
            lines.swap(line_at, other);
            lines.concat()
        }
        _ => {
            let mut out: String = chars[..char_at].iter().collect();
            out.push(with);
            out.extend(&chars[char_at..]);
            out
        }
    }
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn the_scan_takes_every_document_the_writer_makes(text in any_text()) {
        prop_assert!(accepted(&text), "{}", text);
        let staged = Staged::over(text.clone(), &mut RebaseMap::unmoved());
        prop_assert_eq!(staged.map(|staged| staged.text()), Ok(text));
    }

    // What the scan takes, the full parse takes and renders to the same bytes, so a splice carries nothing the parse refuses.
    #[test]
    fn a_damaged_document_is_never_taken_unless_the_parse_reads_the_same_bytes(
        text in any_text(),
        edits in proptest::collection::vec((0u8..6, any::<usize>(), prop_oneof![
            proptest::sample::select("0123456789-+.eE\"\\{}[],: \n\t/ku\u{0}\u{7f}\u{e9}".chars().collect::<Vec<_>>()), any::<char>()]), 1..3),
    ) {
        let mut text = text;
        for (kind, at, with) in edits {
            if !text.is_empty() {
                text = damaged(&text, kind, at, with);
            }
        }
        if accepted(&text) {
            let parsed = decode(&text);
            prop_assert!(parsed.is_some(), "the parse refuses what the scan took: {}", text);
            prop_assert_eq!(full(&parsed.unwrap()), text);
        }
    }
}

#[path = "undoscan_rebase_tests.rs"]
mod rebase_tests;
