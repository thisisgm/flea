// The clipboard is read after the paste was asked for: only the image the ask names may be written.
use super::*;
use crate::backend::opsdispatch::Ops;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::MetadataExt;
use std::sync::{mpsc, Arc, Mutex};

const PNG_A: &[u8] = b"\x89PNG A";
const PNG_B: &[u8] = b"\x89PNG B";

// Pastes over image A, swaps in `now` while the worker's read is held, and returns the reply, the names in the folder and the journal's size.
fn swapped(case: &str, sha256: Option<String>, now: &[u8]) -> (String, Vec<Vec<u8>>, usize) {
    swapped_in(case, sha256, now, |_| None, |_| {})
}

// The same paste into the folder `held` names, which `change` alters while the read is held.
fn swapped_in(
    case: &str,
    sha256: Option<String>,
    now: &[u8],
    held_as: impl FnOnce(&Path) -> Option<(u64, u64)>,
    change: impl FnOnce(&Path),
) -> (String, Vec<Vec<u8>>, usize) {
    let sandbox = TestDir::new(case);
    let dest = sandbox.dir("dest");
    let selection = Arc::new(Mutex::new(PNG_A.to_vec()));
    let (release, held) = mpsc::channel::<()>();
    let (tx, landed) = mpsc::channel();
    let mut ops = Ops::new(tx);
    let mut out = Vec::new();
    let ask = Ask {
        dest: dest.to_str().unwrap().into(),
        name: "a.png".into(),
        sha256,
        held: Ok(held_as(&dest)),
    };
    let offered = Arc::clone(&selection);
    start_with(&mut out, &mut ops, ask, move || {
        held.recv().unwrap();
        Ok(offered.lock().unwrap().clone())
    });
    *selection.lock().unwrap() = now.to_vec();
    change(&dest);
    release.send(()).unwrap();
    let Ok(OpMsg::Pasted { line, entry }) = landed.recv_timeout(Duration::from_secs(10)) else {
        panic!("the paste never answered");
    };
    land(&mut out, &mut ops, line, entry);
    let written = std::fs::read_dir(&dest)
        .unwrap()
        .map(|item| std::fs::read(item.unwrap().path()).unwrap())
        .collect();
    (String::from_utf8(out).unwrap(), written, ops.journal.len())
}

#[test]
fn an_image_copied_before_the_worker_reads_is_never_written() {
    let (said, written, journal) = swapped("pasteimage-swap", Some(image_hash(PNG_A)), PNG_B);
    assert!(
        said.contains(r#""where":"pasteimage""#) && said.contains(CHANGED_MSG),
        "{said}"
    );
    assert!(written.is_empty(), "neither the image nor a temp is left");
    assert_eq!(journal, 0, "there is nothing to undo");
}

#[test]
fn the_named_image_is_written_and_an_ask_without_a_hash_takes_what_is_there() {
    for (case, sha256, now) in [
        ("pasteimage-named", Some(image_hash(PNG_A)), PNG_A),
        ("pasteimage-legacy", None, PNG_B),
    ] {
        let (said, written, journal) = swapped(case, sha256, now);
        assert!(said.contains(r#""t":"made""#), "{case}: {said}");
        assert_eq!((written, journal), (vec![now.to_vec()], 1), "{case}");
    }
}

fn identity(dest: &Path) -> Option<(u64, u64)> {
    let meta = dest.symlink_metadata().unwrap();
    Some((meta.dev(), meta.ino()))
}

#[test]
fn an_open_folder_takes_only_the_named_image_and_only_while_it_stands() {
    let named = || Some(image_hash(PNG_A));
    let (said, written, journal) =
        swapped_in("pasteimage-open", named(), PNG_A, identity, |_| {});
    assert!(said.contains(r#""t":"made""#), "{said}");
    assert_eq!((written, journal), (vec![PNG_A.to_vec()], 1));
    let (said, written, journal) =
        swapped_in("pasteimage-open-newer", named(), PNG_B, identity, |_| {});
    assert!(said.contains(CHANGED_MSG), "{said}");
    assert!(written.is_empty() && journal == 0);
    let replace = |dest: &Path| {
        std::fs::rename(dest, dest.with_extension("aside")).unwrap();
        std::fs::create_dir(dest).unwrap();
    };
    let (said, written, journal) =
        swapped_in("pasteimage-open-gone", named(), PNG_A, identity, replace);
    assert!(said.contains(r#""where":"pasteimage""#), "{said}");
    assert!(written.is_empty() && journal == 0);
}

#[test]
fn an_emptied_clipboard_keeps_its_own_answer() {
    let (said, written, journal) = swapped("pasteimage-emptied", Some(image_hash(PNG_A)), b"");
    assert!(said.contains(r#""code":"emptyclipboard""#), "{said}");
    assert!(written.is_empty() && journal == 0);
}

#[test]
fn a_hash_answer_names_the_png_none_or_the_failure() {
    let sha = image_hash(b"abc");
    assert_eq!(
        sha,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    for (read, tail) in [
        (
            Ok(b"abc".to_vec()),
            format!(r#""ok":true,"sha256":"{sha}""#),
        ),
        (Ok(Vec::new()), r#""ok":true,"sha256":"""#.to_string()),
        (
            Err("no \"x\"".to_string()),
            r#""ok":false,"error":"no \"x\"""#.to_string(),
        ),
    ] {
        assert_eq!(
            hash_line(7, read),
            format!(r#"{{"t":"clip","op":"image","id":7,{tail}}}"#)
        );
    }
}
