//! Names that are not UTF-8 through the terminal's own flows: people read the lossy spelling, files are named by their bytes.
use super::{
    action_key_tests::{drain, listing},
    actions, convert_tests,
    input::Key,
    keymap::Map,
    model::Row,
    parity17, print,
    render::{cards, frame_tests::model},
    wire,
};
use crate::jsondoc::{self, Json};
use flea::bytename::{exact, name_text, ExactText as _};
use std::path::Path;

fn raw_name() -> String {
    name_text(b"bad\xff.txt").into_owned()
}
fn told(m: &mut super::model::Model, w: &mut wire::Wire, pairs: Vec<(&str, Json)>) {
    let line = Json::Obj(pairs.into_iter().map(|(key, value)| (key.into(), value)).collect());
    m.receive(line, w).unwrap();
}

#[test]
fn rename_edits_the_lossy_spelling_and_keeps_the_exact_source() {
    let (mut w, reader) = wire::echo_wire();
    let dir = crate::backend::testdir::TestDir::new("tui-rename-raw");
    std::fs::write(dir.path().join(exact(raw_name())), "x").unwrap();
    let mut m = listing(&mut w, "default");
    m.path = dir.path().to_owned();
    let row = Json::Obj(vec![("n".into(), wire::word(&raw_name()))]);
    m.rows.insert(m.cursor, Row::parse(&row, &[]));
    actions::key(&mut m, &Key::character('r', ""), &Map::load(), &mut w).unwrap();
    let editor = m.editor.as_ref().expect("the rename field opens");
    assert_eq!(editor.value, "bad\u{fffd}.txt");
    assert_eq!(editor.path, m.path.join(exact(raw_name())));
    // Pressing Return without editing must close the field without sending a rename.
    actions::key(&mut m, &Key::named("Return", ""), &Map::load(), &mut w).unwrap();
    assert!(m.editor.is_none());
    let emitted = drain(&mut w);
    assert!(
        emitted.iter().all(|v| wire::text(v, "c") != "rename"),
        "unedited Enter on non-UTF-8 name must not send rename: {emitted:?}"
    );
    // Editing the name and pressing Return sends rename with the exact raw source path.
    actions::key(&mut m, &Key::character('r', ""), &Map::load(), &mut w).unwrap();
    m.editor.as_mut().unwrap().value = "fixed.txt".into();
    actions::key(&mut m, &Key::named("Return", ""), &Map::load(), &mut w).unwrap();
    let emitted = drain(&mut w);
    let rename = emitted
        .iter()
        .find(|v| wire::text(v, "c") == "rename")
        .expect("edited rename must emit rename command");
    assert_eq!(
        wire::text(rename, "path"),
        m.path.join(exact(raw_name())).exact_text()
    );
    assert_eq!(wire::text(rename, "to"), "fixed.txt");
    wire::finish(w, reader);
}

#[test]
fn a_convert_card_reads_lossy_and_never_shows_a_hex_tail() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = convert_tests::opened(&mut w, "photo.png");
    let folder = format!("/fx/{}", name_text(b"d\xfe"));
    m.converting.card.as_mut().unwrap().paths = vec![format!("{folder}/{}", name_text(b"p\xff.png"))];
    let shown = convert_tests::frame(&m);
    assert!(shown.contains("p\u{fffd}.png"), "{shown}");
    assert!(shown.contains("/fx/d\u{fffd}/"), "{shown}");
    assert!(!shown.contains("64fe") && !shown.contains("70ff"), "{shown}");
    wire::finish(w, reader);
}

#[test]
fn a_print_card_stays_open_in_a_folder_that_is_not_utf8() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = model();
    let folder = format!("/fx/{}", name_text(b"d\xfe"));
    m.path = exact(&folder);
    print::open(&mut m, &mut w, false).unwrap();
    m.printing.card.as_mut().unwrap().paths = vec![format!("{folder}/{}", raw_name())];
    let shown = convert_tests::frame(&m);
    assert!(shown.contains("bad\u{fffd}.txt") && !shown.contains("626164ff"), "{shown}");
    print::receive(&mut m, &Json::Obj(vec![("t".into(), wire::word("listed")), ("path".into(), wire::word(&folder))]), &mut w).unwrap();
    assert!(m.printing.card.is_some(), "a relist of the same folder keeps the card");
    print::receive(&mut m, &jsondoc::parse(r#"{"t":"listed","path":"/fx/other"}"#).unwrap(), &mut w).unwrap();
    assert!(m.printing.card.is_none(), "another folder closes it");
    wire::finish(w, reader);
}

#[test]
fn follow_link_selects_a_target_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt as _;
    let dir = crate::backend::testdir::TestDir::new("tui-follow-raw");
    let target = dir.path().join(std::ffi::OsStr::from_bytes(b"bad\xff.txt"));
    std::fs::write(&target, "x").unwrap();
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "yazi");
    m.parity17.follow = Some((5, "/link".into(), w.listing));
    m.pending = None;
    let reply = Json::Obj(vec![
        ("t".into(), wire::word("linktarget")),
        ("id".into(), wire::number(5)),
        ("path".into(), wire::word("/link")),
        ("directory".into(), wire::word(dir.path().to_str().unwrap())),
        ("name".into(), wire::word(&raw_name())),
    ]);
    assert!(parity17::receive(&mut m, &reply, &mut w).unwrap());
    assert_eq!(m.restore_path, Some(target), "{}", m.error);
    drain(&mut w);
    wire::finish(w, reader);
}

#[test]
fn properties_and_a_failed_transfer_read_the_lossy_name() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = model();
    let path = format!("/fx/{}", raw_name());
    let facts = cards::properties(&Json::Obj(vec![("path".into(), wire::word(&path)), ("kind".into(), wire::word("File"))]), &m.i18n);
    assert_eq!(facts[0].1, "/fx/bad\u{fffd}.txt");
    told(&mut m, &mut w, vec![("t", wire::word("transferitem")), ("name", wire::word(&raw_name())), ("ok", Json::Bool(false)), ("err", wire::word("refused"))]);
    assert_eq!(m.error, "bad\u{fffd}.txt: refused");
    assert_eq!(Path::new(&path).parent(), Some(Path::new("/fx")));
    wire::finish(w, reader);
}

// A rename that landed without an undo step closes the field; one whose first look failed keeps the typed name, whatever bytes the old one has.
#[test]
fn a_journal_error_ends_a_rename_only_when_it_names_the_new_path() {
    let (mut w, reader) = wire::echo_wire();
    let dir = crate::backend::testdir::TestDir::new("tui-rename-journal");
    for name in ["old.txt".to_string(), raw_name()] {
        let old = dir.path().join(exact(name));
        let missing = crate::backend::ops::rename(&old, "fixed.txt").unwrap_err();
        assert_eq!(missing.where_, "journal");
        let silent = crate::backend::iomount::not_responding("journal", &old, dir.path());
        let new = dir.path().join("fixed.txt").exact_text().into_owned();
        for (path, pending) in [(missing.path, Some(false)), (silent.path, Some(false)), (new, None), ("/other".into(), Some(true))] {
            let mut m = listing(&mut w, "default");
            m.editor = Some(super::editor::Editor::new("rename", "fixed.txt".into(), old.clone()));
            m.editor.as_mut().unwrap().pending = true;
            told(&mut m, &mut w, vec![
                ("t", wire::word("error")), ("where", wire::word("journal")), ("path", wire::word(&path)), ("msg", wire::word("no answer")),
            ]);
            assert_eq!(m.editor.as_ref().map(|editor| (editor.pending, editor.value.as_str())), pending.map(|pending| (pending, "fixed.txt")), "{path:?}");
        }
    }
    wire::finish(w, reader);
}
