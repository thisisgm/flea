use super::*;
use crate::ui_logic_file_clipboard::harness::english;

#[test]
fn paste_image_selection_changes_preserve_file_and_image_distinction() {
    let mut session = Session::new();
    session.foreign("image", Vec::new(), String::new());
    assert!(session.image_available());
    assert!(!session.available());
    session.foreign("none", Vec::new(), String::new());
    assert!(!session.image_available());
    session.foreign("image", Vec::new(), String::new());
    session.set(0, vec!["/files/a".into()], false);
    assert!(!session.image_available());
    assert!(session.available());
}

#[test]
fn copied_text_is_known_apart_from_files_and_images() {
    let mut session = Session::new();
    session.foreign("text", Vec::new(), String::new());
    assert!(session.text_available());
    assert!(!session.available() && !session.image_available());
    let revision = session.revision();
    session.foreign("image", Vec::new(), String::new());
    assert!(!session.text_available() && session.image_available());
    assert_ne!(session.revision(), revision);
    session.foreign("text", Vec::new(), String::new());
    session.set(0, vec!["/files/a".into()], false);
    assert!(!session.text_available() && session.available());
}

#[test]
fn paste_image_late_read_cannot_enable_paste_for_an_old_offer() {
    let mut session = Session::new();
    let en = english();
    session.on_changed(0, "none", Vec::new(), String::new(), "watch lost");
    session.read_for_paste(&en, 0, PendingPaste::transfer("/files"));
    session.foreign("none", Vec::new(), String::new());
    session.on_get(0, true, "image", Vec::new(), String::new());
    assert!(!session.image_available());
    session.read_for_paste(&en, 0, PendingPaste::transfer("/files"));
    session.on_get(0, true, "image", Vec::new(), String::new());
    assert!(session.image_available());
}

#[test]
fn a_failed_watch_reads_first_unless_the_selection_is_still_being_published() {
    let en = english();
    let mut session = Session::new();
    session.set(0, vec!["/files/a".into()], false);
    session.on_changed(0, "none", Vec::new(), String::new(), "watch lost");
    assert!(session.reads_now(0), "the copy in flight is the selection");
    session.on_changed(0, "cut", vec!["/old/a".into()], "A".into(), "");
    assert!(
        !session.reads_now(0),
        "the watch is back, but this may be from before the copy"
    );
    session.on_changed(0, "none", Vec::new(), String::new(), "watch lost");
    assert_eq!(session.pending_sets(), 1);
    assert!(!session.reads_now(0), "the copy in flight was displaced");
    let (_, read) = session.read_for_paste(&en, 0, PendingPaste::transfer("/files"));
    assert_eq!(read, ReadOut::Wait);
    session.set(0, vec!["/files/b".into()], false);
    assert!(session.reads_now(0), "a newer copy vouches for itself");
}

#[test]
fn only_a_copy_the_system_clipboard_refused_is_held_alone() {
    let en = english();
    let mut session = Session::new();
    let files = || vec!["/files/a".to_string()];
    assert!(!session.held_alone());
    session.set(0, files(), true);
    assert!(!session.held_alone(), "still being published");
    session.on_set(&en, 0, true, "T", "");
    session.on_changed(0, "none", Vec::new(), String::new(), "watch lost");
    assert!(
        !session.held_alone(),
        "another application may have replaced a published copy"
    );
    session.set(0, files(), true);
    session.on_set(&en, 0, false, "", "refused");
    assert!(session.held_alone());
    session.foreign("cut", files(), String::new());
    assert!(!session.held_alone());
    // A refusal that comes after a newer copy says nothing about that copy.
    session.set(0, files(), false);
    session.set(0, vec!["/files/b".into()], false);
    session.on_set(&en, 0, false, "", "refused");
    assert!(!session.held_alone());
}
