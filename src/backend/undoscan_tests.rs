// The scan against the full parse, and every journal operation against a reference that parses and renders the whole file.
use super::scan;
use crate::backend::redo::{Folders, Replay};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Step, DEPTH};
use crate::backend::undocodec::proptests::{entry, identity as any_identity, step as any_step};
use crate::backend::undocodec::{decode, encode};
use crate::backend::undorebase::RebaseMap;
use crate::backend::undoshare::{claim_redo, claim_undo, finish_redone, finish_undone, push_entry, Doc, Shared, StoredRedo, JOURNAL_FILE};
use crate::backend::undostage::{read, Read, Staged};
use crate::error::FleaError;
use crate::jsondoc::render;
use proptest::prelude::*;
use std::path::{Path, PathBuf};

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
    let saved = (any_step(), proptest::option::of(any_identity()), proptest::option::of(any_identity()), proptest::option::of(any_identity()))
        .prop_map(|(step, input, parent, folder)| (step, input, parent.map(|id| (PathBuf::from("/p \"q\"\u{1}"), id)), folder));
    // A record with no refusal holds its steps.
    let redo = (proptest::collection::vec(saved, 0..3), proptest::option::of(any::<String>()));
    (proptest::collection::vec(entry(), 0..4), proptest::collection::vec(redo, 0..3), any::<u64>(), prop_oneof![Just(0), any::<u64>()])
        .prop_map(|(undo, redo, push_gen, job_gen)| {
            let redo = redo.into_iter().map(|(steps, refused)| match refused {
                None => StoredRedo::Ok(Replay::from_steps("redo".into(), steps)),
                Some(path) => StoredRedo::Err(FleaError { where_: "redo".into(), path, msg: "no \\ way\n".into() }),
            }).collect();
            full(&Doc { undo, redo, push_gen, job_gen })
        })
}

// Damage a file can carry: a cut, a changed character, and a line lost, doubled or moved into another's place.
fn damaged(text: &str, kind: u8, at: usize, with: char) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (char_at, line_at) = (at % chars.len(), at % lines.len());
    match kind {
        0 => chars[..char_at].iter().collect(),
        1 => chars.iter().enumerate().map(|(n, c)| if n == char_at { with } else { *c }).collect(),
        2 => { lines.remove(line_at); lines.concat() }
        3 => { lines.insert(line_at, lines[line_at]); lines.concat() }
        4 => { let other = (at / 7) % lines.len(); lines.swap(line_at, other); lines.concat() }
        _ => { let mut out: String = chars[..char_at].iter().collect(); out.push(with); out.extend(&chars[char_at..]); out }
    }
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn the_scan_takes_every_document_the_writer_makes(text in any_text()) {
        prop_assert!(accepted(&text), "{}", text);
        let staged = Staged::over(text.clone(), &RebaseMap::unmoved());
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

// The operations as they were: one full parse, one walk, one full render.
struct Reference(Doc);

impl Reference {
    fn rebase(&mut self, pairs: &[(ItemIdentity, ItemIdentity)]) {
        for (old, new) in pairs {
            self.0.undo.iter_mut().for_each(|entry| entry.rebase(old, new));
            for stored in &mut self.0.redo {
                if let StoredRedo::Ok(replay) = stored { replay.rebase(old, new); }
            }
        }
    }

    fn push(&mut self, entry: &Entry) {
        self.rebase(&pairs_of(entry));
        self.join(entry);
        self.0.redo.clear();
        self.0.push_gen = self.0.push_gen.wrapping_add(1);
        self.0.job_gen = self.0.job_gen.wrapping_add(1);
    }

    fn join(&mut self, entry: &Entry) {
        self.0.undo.push(entry.clone());
        if self.0.undo.len() > DEPTH { self.0.undo.remove(0); }
    }

    fn finish_undone(&mut self, undone: Option<(Entry, Folders)>, changes: &[(ItemIdentity, ItemIdentity)], claimed: u64) {
        self.rebase(changes);
        if let Some((entry, folders)) = undone && self.0.push_gen == claimed {
            self.0.redo.extend(Replay::capture(entry, folders).map(|replay| replay.map_or_else(StoredRedo::Err, StoredRedo::Ok)));
            if self.0.redo.len() > MAX_REDOS { self.0.redo.remove(0); }
        }
    }

    fn finish_redone(&mut self, entry: &Entry, changes: &[(ItemIdentity, ItemIdentity)], failed: bool) {
        self.rebase(changes);
        if !entry.steps.is_empty() {
            self.0.push_gen = self.0.push_gen.wrapping_add(1);
            self.0.job_gen = self.0.job_gen.wrapping_add(1);
            self.join(entry);
        }
        if failed { self.0.redo.clear(); }
    }
}

fn pairs_of(entry: &Entry) -> Vec<(ItemIdentity, ItemIdentity)> {
    entry.steps.iter().filter_map(|step| match step {
        Step::Moved { before, after, .. } => Some((before.clone(), after.clone())),
        _ => None,
    }).collect()
}

// Real files of the sandbox besides invented items, so a captured replay holds identities a later move can name.
fn pick(root: &Path, draw: u64) -> ItemIdentity {
    if draw.is_multiple_of(3) {
        return ItemIdentity::inspect(&root.join(format!("f{}", draw as usize / 3 % FILES))).unwrap();
    }
    let born = [None, Some((1, 1)), Some((2, 2))][(draw >> 8) as usize % 3];
    ItemIdentity::from_parts(1, (draw >> 16) % INODES, 0o100000, (draw >> 24) % LENGTHS, (0, 0), (0, 0), born)
}

fn small_entry(root: &Path, draws: &[u64]) -> Entry {
    let steps = draws.iter().map(|&draw| {
        let path = root.join(format!("f{}", draw as usize / 5 % FILES));
        let (id, other) = (pick(root, draw >> 3), pick(root, draw >> 9));
        match draw % 5 {
            0 | 1 => Step::Moved { from: path, to: root.join("a \"b\" \u{e9}"), before: id, after: other, rename_fat: draw & 64 != 0 },
            2 => Step::Copied { from: path, to: root.join("copy"), source: id, created: other, manifest: None, manifest_nonce: Some(draw), merge: false, rename_fat: false },
            3 => Step::MadeDir { path, identity: id },
            _ => Step::Tags { path, before: None, after: Some(vec![82, 101]), dev: 1, ino: draw, born: None, generation: None },
        }
    }).collect();
    Entry { op: "op \"x\"".into(), steps }
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    // Push, undo, redo and their moves in any order leave the bytes the full parse and render left.
    #[test]
    fn any_sequence_of_operations_writes_the_bytes_the_full_render_wrote(
        ops in proptest::collection::vec((0u8..6, proptest::collection::vec(any::<u64>(), 1..4), any::<bool>()), 1..24),
    ) {
        let sandbox = TestDir::new("undoscan-sequence");
        for n in 0..FILES {
            std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
        }
        let runtime = sandbox.path().join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let mut old = Reference(Doc { undo: Vec::new(), redo: Vec::new(), push_gen: 0, job_gen: 0 });
        for (op, draws, flag) in ops {
            let entry = small_entry(sandbox.path(), &draws);
            let changes = pairs_of(&small_entry(sandbox.path(), &draws.iter().map(|draw| draw.rotate_left(20)).collect::<Vec<_>>()));
            match op {
                0..=2 => {
                    prop_assert!(push_entry(&shared, &entry).is_ok());
                    old.push(&entry);
                }
                3 | 4 => {
                    let claimed = claim_undo(&shared).unwrap();
                    prop_assert_eq!(claimed.as_ref().map(|(entry, _)| entry), old.0.undo.last());
                    let Some((undone, claimed)) = claimed else { continue };
                    old.0.undo.pop();
                    old.0.job_gen += 1;
                    if flag && op == 4 {
                        // Another window files an operation between the claim and its finish.
                        prop_assert!(push_entry(&shared, &entry).is_ok());
                        old.push(&entry);
                    }
                    let spent = (op == 3 || flag).then_some(undone);
                    finish_undone(&shared, spent.clone().map(|entry| (entry, Vec::new())), &changes, claimed).unwrap();
                    old.finish_undone(spent.map(|entry| (entry, Vec::new())), &changes, claimed);
                }
                _ => {
                    let claimed = claim_redo(&shared).unwrap();
                    prop_assert_eq!(claimed.is_some(), old.0.redo.pop().is_some());
                    if claimed.is_none() { continue }
                    old.0.job_gen += 1;
                    let redone = if draws.len() > 2 { Entry { op: "none".into(), steps: Vec::new() } } else { entry };
                    finish_redone(&shared, redone.clone(), &changes, flag).unwrap();
                    old.finish_redone(&redone, &changes, flag);
                }
            }
            prop_assert_eq!(std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap(), full(&old.0));
        }
    }
}

// Three entries of the writer's own bytes, the newest a rename.
fn history(root: &Path) -> String {
    let undo = (0..3).map(|n| small_entry(root, &[n * 5, n * 5 + 2, n * 5 + 3, n * 5 + 4])).collect();
    full(&Doc { undo, redo: Vec::new(), push_gen: 3, job_gen: 3 })
}

// A cut or altered record anywhere in the file, however old, refuses the push and keeps every byte.
#[test]
fn a_damaged_older_entry_refuses_the_push_and_keeps_the_file() {
    let sandbox = TestDir::new("undoscan-damage");
    for n in 0..FILES {
        std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
    }
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let journal = runtime.join(JOURNAL_FILE);
    let whole = history(sandbox.path());
    let mkdir = small_entry(sandbox.path(), &[3]);
    std::fs::write(&journal, &whole).unwrap();
    assert!(push_entry(&shared, &mkdir).is_ok(), "the whole history takes the push");
    let mut texts: Vec<String> = (1..whole.len() - 1).step_by(97).filter(|at| whole.is_char_boundary(*at)).map(|at| whole[..at].to_string()).collect();
    for (good, bad) in [("\"from\": \"/", "\"from\": \""), ("\"k\": \"md\"", "\"k\": \"local\""), ("\"k\": 32768", "\"k\": 32769"),
        ("\"born\": null", "\"born\": nil"), ("\"steps\": [", "\"future\": 1,\n      \"steps\": ["), ("\"v\": 3", "\"v\": 4"), ("\"nonce\": ", "\"nonce\": -")] {
        assert!(whole.contains(good), "{good}");
        texts.push(whole.replacen(good, bad, 1));
    }
    for text in texts {
        std::fs::write(&journal, &text).unwrap();
        assert!(push_entry(&shared, &mkdir).is_err(), "a push took a damaged history:\n{text}");
        assert_eq!(std::fs::read_to_string(&journal).unwrap(), text, "a refused push changed the file");
    }
}

// Another version or spelling the parse reads is taken by the parse, and the push writes this writer's form of it.
#[test]
fn an_older_version_and_another_spelling_still_take_the_push() {
    let sandbox = TestDir::new("undoscan-spelling");
    for n in 0..FILES {
        std::fs::write(sandbox.path().join(format!("f{n}")), "x").unwrap();
    }
    let runtime = sandbox.path().join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let whole = history(sandbox.path());
    let mkdir = small_entry(sandbox.path(), &[3]);
    for text in [whole.replacen("\"v\": 3", "\"v\": 2", 1), whole.replace('\n', "\n "), whole.trim_end().to_string(), whole.replacen("\"op\"", "\"\\u006fp\"", 1)] {
        assert!(!accepted(&text) && matches!(read(&text), Read::Doc(..)), "only the parse takes it:\n{text}");
        std::fs::write(runtime.join(JOURNAL_FILE), &text).unwrap();
        assert!(push_entry(&shared, &mkdir).is_ok());
        let mut old = Reference(decode(&whole).unwrap());
        old.push(&mkdir);
        assert_eq!(std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap(), full(&old.0));
    }
}
