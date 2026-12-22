//! An image paste is bound to the one PNG of its gesture, also where GPUI saw only the text beside it.
use super::paste_offer_tests::{png, stop, text, write, ENDED, PNG};
use super::paste_origin_tests::EMPTY;
use super::paste_path_tests::{folder, notice, open, place, settle, wrote_files, NONE, NOTHING};
use super::{key, reply, Handle};
use crate::window::user_keys_tests::cleanup;
use flea::ui_logic_file_clipboard::image_hash;
use gpui::{
    ClipboardEntry, ClipboardItem, MimePayload, MimeRepresentation, SelectionIntent, TestAppContext,
};

pub(super) const SHA: &str = "aaaa";
const CHANGED: &str = "Still reading the clipboard; try again.";

/// Text with a PNG offered beside it: GPUI names the image type and never fetches the bytes.
pub(super) fn mixed(value: &str) -> ClipboardItem {
    let fetched = [MimeRepresentation::new("text/plain", value.as_bytes())];
    let payload = MimePayload::new(fetched, SelectionIntent::Copy)
        .with_offered_types(["text/plain".to_owned(), "image/png".to_owned()]);
    ClipboardItem {
        entries: vec![ClipboardEntry::Mime(payload), value.to_owned().into()],
    }
}

/// Answers the one hash the paste asked the backend for.
pub(super) fn name_image(cx: &mut TestAppContext, handle: Handle, sent: &[String], sha: &str) {
    let answer = format!(r#""ok":true,"sha256":"{sha}""#);
    answer_hash(cx, handle, sent, &answer);
}

fn answer_hash(cx: &mut TestAppContext, handle: Handle, sent: &[String], answer: &str) {
    let mut asked = sent.iter().filter(|line| line.contains("clipImage"));
    let line = asked
        .next()
        .unwrap_or_else(|| panic!("no hash asked: {sent:?}"));
    assert!(asked.next().is_none(), "asked once: {sent:?}");
    let id = flea::json::field_usize(line, "id").expect("the ask has an id");
    reply(
        cx,
        handle,
        &format!(r#"{{"t":"clip","op":"image","id":{id},{answer}}}"#),
    );
    cx.run_until_parked();
}

// Presses the paste over a mixed offer the watch has not reported yet, up to the question for its hash.
fn asked(cx: &mut TestAppContext, item: &ClipboardItem) -> (Handle, Vec<String>, Lines) {
    let (handle, mut lines) = open(cx);
    write(cx, item);
    key(cx, handle, "ctrl-v");
    lines();
    reply(cx, handle, &PNG.replace("OP", "get"));
    cx.run_until_parked();
    let sent = lines();
    (handle, sent, Box::new(lines))
}

type Lines = Box<dyn FnMut() -> Vec<String>>;

#[gpui::test]
fn a_mixed_offer_pastes_the_png_the_backend_named(cx: &mut TestAppContext) {
    let (handle, sent, mut lines) = asked(cx, &mixed("a cell"));
    assert!(
        !wrote_files(&sent),
        "nothing is written before its name: {sent:?}"
    );
    name_image(cx, handle, &sent, SHA);
    settle(cx, handle);
    let sent = lines();
    assert!(
        sent.iter()
            .any(|line| line.contains("pasteimage") && line.contains(r#""sha256":"aaaa""#)),
        "{sent:?}"
    );
    stop(cx, handle);
}

#[gpui::test]
fn an_equal_text_beside_another_png_is_a_newer_offer(cx: &mut TestAppContext) {
    let (first, second) = (mixed("a cell"), mixed("a cell"));
    assert_eq!(first, second, "GPUI cannot tell the two by value");
    // Copied while the backend names the image, with and without the watch reporting it.
    for reported in [false, true] {
        let (handle, sent, mut lines) = asked(cx, &first);
        write(cx, &second);
        if reported {
            reply(cx, handle, &PNG.replace("OP", "changed"));
        }
        name_image(cx, handle, &sent, "bbbb");
        settle(cx, handle);
        let sent = lines();
        assert!(!wrote_files(&sent), "reported {reported}: {sent:?}");
        assert_eq!(notice(cx, handle), CHANGED);
        stop(cx, handle);
    }
    // Copied before the backend answered for files, so its image is never even asked about.
    let (handle, mut lines) = open(cx);
    write(cx, &first);
    key(cx, handle, "ctrl-v");
    write(cx, &second);
    lines();
    reply(cx, handle, &PNG.replace("OP", "get"));
    settle(cx, handle);
    assert!(lines().is_empty());
    assert_eq!(notice(cx, handle), CHANGED);
    stop(cx, handle);
}

#[gpui::test]
fn an_image_copied_after_the_watch_failed_never_names_itself(cx: &mut TestAppContext) {
    // The gesture's image is known to the board alone, or to GPUI as well.
    for first in [None, Some(mixed("a cell"))] {
        let (handle, mut lines) = open(cx);
        if let Some(item) = &first {
            write(cx, item);
        }
        reply(cx, handle, &PNG.replace("OP", "changed"));
        lines();
        key(cx, handle, "ctrl-v");
        cx.run_until_parked();
        let sent = lines();
        reply(cx, handle, ENDED);
        write(cx, &png(2));
        let asked = sent.iter().any(|line| line.contains("clipImage"));
        assert_eq!(asked, first.is_some(), "{sent:?}");
        if asked {
            name_image(cx, handle, &sent, &image_hash(&[2]));
        }
        settle(cx, handle);
        let sent = lines();
        assert!(!wrote_files(&sent), "{first:?}: {sent:?}");
        assert_eq!(notice(cx, handle), CHANGED);
        stop(cx, handle);
    }
}

#[gpui::test]
fn an_image_the_backend_cannot_name_is_said_and_never_pasted(cx: &mut TestAppContext) {
    for (answer, said) in [
        (r#""ok":true,"sha256":"""#, NOTHING),
        (r#""ok":false,"error":"the clipboard did not answer""#, ""),
    ] {
        let (handle, sent, mut lines) = asked(cx, &mixed("a cell"));
        answer_hash(cx, handle, &sent, answer);
        settle(cx, handle);
        assert!(!wrote_files(&lines()), "{answer}");
        assert_eq!(notice(cx, handle), said, "{answer}");
        let errors = super::edit(cx, handle, |shell, _, cx| {
            shell.status_messages(cx, |messages, _| {
                let errors = messages.errors().iter();
                errors.map(|entry| entry.text.clone()).collect::<Vec<_>>()
            })
        });
        assert_eq!(errors.len(), usize::from(said.is_empty()), "{answer}");
        assert!(
            errors.iter().all(|error| error.contains("did not answer")),
            "{errors:?}"
        );
        stop(cx, handle);
    }
}

#[gpui::test]
fn an_image_only_the_backend_saw_is_said_to_be_still_read(cx: &mut TestAppContext) {
    // GPUI held no offer at the press, so what the backend finds decides the words and writes nothing.
    for (found, said) in [(PNG.replace("OP", "get"), CHANGED), (EMPTY.into(), NOTHING)] {
        let (handle, mut lines) = open(cx);
        lines();
        key(cx, handle, "ctrl-v");
        assert!(lines().iter().any(|line| line.contains("clipGet")));
        reply(cx, handle, &found);
        settle(cx, handle);
        let sent = lines();
        assert!(sent.is_empty(), "no hash and no image: {sent:?}");
        assert_eq!(notice(cx, handle), said, "{found}");
        stop(cx, handle);
    }
}

#[gpui::test]
fn an_older_hash_never_stands_in_for_a_newer_paste(cx: &mut TestAppContext) {
    let (handle, first, mut lines) = asked(cx, &mixed("a cell"));
    write(cx, &mixed("a cell"));
    reply(cx, handle, &PNG.replace("OP", "changed"));
    key(cx, handle, "ctrl-v");
    let second = lines();
    name_image(cx, handle, &first, "aaaa");
    assert!(!wrote_files(&lines()), "the older answer pastes nothing");
    name_image(cx, handle, &second, "bbbb");
    settle(cx, handle);
    let sent = lines();
    assert!(
        sent.len() == 1 && sent[0].contains(r#""sha256":"bbbb""#),
        "{sent:?}"
    );
    stop(cx, handle);
}

#[gpui::test]
fn a_copied_path_opens_though_an_image_arrives_before_the_answer(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let file = format!("{dir}/a.txt");
    std::fs::write(&file, "x").unwrap();
    for (path, watched) in [(&dir, false), (&dir, true), (&file, false), (&file, true)] {
        let (handle, mut lines) = open(cx);
        if watched {
            reply(cx, handle, NONE);
        }
        write(cx, &text(path));
        key(cx, handle, "ctrl-v");
        write(cx, &png(2));
        reply(cx, handle, &PNG.replace("OP", "changed"));
        if !watched {
            reply(cx, handle, EMPTY);
        }
        settle(cx, handle);
        assert_eq!(place(cx, handle), dir, "{path} watched: {watched}");
        let sent = lines();
        assert!(!wrote_files(&sent), "{path} watched: {watched} {sent:?}");
        stop(cx, handle);
    }
    cleanup(&root);
}
