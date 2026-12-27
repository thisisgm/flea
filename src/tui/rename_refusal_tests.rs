use super::Batch;
use crate::backend::testdir::TestDir;
use crate::jsondoc::{self, Json};
use crate::tui::{
    action_key_tests::{drain, listing},
    actions,
    editor::Editor,
    input::Key,
    keymap::Map,
    model::Model,
    wire::{self, text, Wire},
};

use std::path::Path;

const LOOK: &str = "the server could not confirm this rename, so look at both names";

fn press(m: &mut Model, w: &mut Wire, name: &str) {
    actions::key(m, &Key::named(name, ""), &Map::load(), w).unwrap();
}
fn refuse(m: &mut Model, w: &mut Wire, kind: &str, path: &Path) {
    let line = format!(r#"{{"t":"error","where":"{kind}","path":"{}","msg":"{LOOK}"}}"#, path.display());
    m.receive(jsondoc::parse(&line).unwrap(), w).unwrap();
}
fn sent(w: &mut Wire, command: &str) -> usize {
    drain(w).iter().filter(|line: &&Json| text(line, "c") == command).count()
}
// The rename is over: the folder was read again, the reason stays, Escape sends nothing and the next key moves.
fn over(m: &mut Model, w: &mut Wire) {
    let lines = drain(w);
    let count = |command| lines.iter().filter(|line| text(line, "c") == command).count();
    assert_eq!((count("rename"), count("list")), (0, 1));
    assert_eq!(m.error, format!("rename: {LOOK}"));
    m.receive(jsondoc::parse(r#"{"t":"listed","n":2}"#).unwrap(), w).unwrap();
    m.receive(jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"file"},{"n":"new"}]}"#).unwrap(), w).unwrap();
    press(m, w, "Escape");
    assert_eq!(sent(w, "rename"), 0);
    press(m, w, "Home");
    press(m, w, "Down");
    assert_eq!(m.cursor, 1);
}

#[test]
fn a_rename_that_leaves_both_names_closes_the_editor() {
    for kind in ["rename-stranded", "rename-kept"] {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let dir = TestDir::new("tui-rename-refused");
        let file = dir.file("file", "one");
        // The backend names the old path or the new one.
        let named = if kind == "rename-kept" { file.clone() } else { dir.join("new") };
        let mut editor = Editor::rename("file".into(), file, false).unwrap();
        editor.replace("new".into());
        m.editor = Some(editor);
        press(&mut m, &mut w, "Return");
        assert_eq!(sent(&mut w, "rename"), 1);
        refuse(&mut m, &mut w, kind, &named);
        assert!(m.editor.is_none(), "{kind}");
        over(&mut m, &mut w);
        wire::finish(w, reader);
    }
}

#[test]
fn a_bulk_rename_that_leaves_both_names_sends_no_more() {
    for kind in ["rename-stranded", "rename-kept"] {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let dir = TestDir::new("tui-bulk-refused");
        let mut batch = Batch::new(vec![dir.file("a", "one"), dir.file("b", "two")]).unwrap();
        batch.validate("c\nd\n").unwrap();
        m.bulk = Some(batch);
        m.next_rename(&mut w).unwrap();
        assert_eq!(sent(&mut w, "rename"), 1);
        refuse(&mut m, &mut w, kind, &dir.join(if kind == "rename-kept" { "a" } else { "c" }));
        assert!(m.bulk.is_none() && m.menu_action.is_empty(), "{kind}");
        over(&mut m, &mut w);
        wire::finish(w, reader);
    }
}

#[test]
fn a_bulk_rename_stops_on_a_journal_error_for_either_path() {
    for named in ["a", "c"] {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let dir = TestDir::new("tui-bulk-journal-refused");
        let mut batch = Batch::new(vec![dir.file("a", "one"), dir.file("b", "two")]).unwrap();
        batch.validate("c\nd\n").unwrap();
        m.bulk = Some(batch);
        m.next_rename(&mut w).unwrap();
        assert_eq!(sent(&mut w, "rename"), 1);
        refuse(&mut m, &mut w, "journal", &dir.join(named));
        assert!(m.bulk.is_none() && m.menu_action.is_empty(), "{named}");
        let lines = drain(&mut w);
        let count = |command| lines.iter().filter(|line| text(line, "c") == command).count();
        assert_eq!((count("rename"), count("list")), (0, 1), "{named}");
        assert_eq!(m.error, format!("journal: {LOOK}"));
        wire::finish(w, reader);
    }
}

// Undo answers the same kinds late, while the next rename is typed, sent or runs in bulk.
#[test]
fn a_refused_undo_leaves_another_rename_alone() {
    for kind in ["rename-stranded", "rename-kept"] {
        for (sent_too, own) in [(false, false), (false, true), (true, false)] {
            let (mut w, reader) = wire::echo_wire();
            let mut m = listing(&mut w, "default");
            let dir = TestDir::new("tui-undo-refused");
            let (undone, next) = (dir.file("undone", "one"), dir.file("next", "two"));
            actions::act(&mut m, "undo", &mut w).unwrap();
            m.editor = Some(Editor::rename("next".into(), next.clone(), false).unwrap());
            actions::key(&mut m, &Key::character('x', ""), &Map::load(), &mut w).unwrap();
            if sent_too {
                press(&mut m, &mut w, "Return");
            }
            assert_eq!(sent(&mut w, "rename"), usize::from(sent_too));
            refuse(&mut m, &mut w, kind, if own { &next } else { &undone });
            let editor = m.editor.as_ref().expect("the typed name stays");
            assert_eq!((editor.value.as_str(), editor.pending), ("x", sent_too), "{kind}");
            assert_eq!(m.error, format!("rename: {LOOK}"));
            assert_eq!(sent(&mut w, "list"), 0);
            wire::finish(w, reader);
        }
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let dir = TestDir::new("tui-undo-refused-bulk");
        let mut batch = Batch::new(vec![dir.file("a", "one"), dir.file("b", "two")]).unwrap();
        batch.validate("c\nd\n").unwrap();
        m.bulk = Some(batch);
        m.next_rename(&mut w).unwrap();
        refuse(&mut m, &mut w, kind, &dir.join("undone"));
        let line = format!(r#"{{"t":"renamed","ok":true,"path":"{}"}}"#, dir.join("c").display());
        m.receive(jsondoc::parse(&line).unwrap(), &mut w).unwrap();
        assert_eq!(sent(&mut w, "rename"), 2, "{kind}");
        wire::finish(w, reader);
    }
}

#[test]
fn a_refused_undo_in_the_displayed_folder_refreshes_once() {
    for kind in ["rename-stranded", "rename-kept"] {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let path = m.path.join("file");
        refuse(&mut m, &mut w, kind, &path);
        assert_eq!(sent(&mut w, "list"), 1, "{kind}");
        assert_eq!(m.error, format!("rename: {LOOK}"));
        wire::finish(w, reader);
    }
}

#[test]
fn a_foreign_undo_refusal_preserves_navigation_and_selection() {
    let outcomes = ["rename-stranded", "rename-kept"].map(|kind| {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let foreign = TestDir::new("tui-foreign-undo-refused");
        actions::act(&mut m, "undo", &mut w).unwrap();
        actions::act(&mut m, "toggleSelect", &mut w).unwrap();
        assert!(m.selected.contains(&0));

        let changed = format!(r#"{{"t":"changed","path":"{}"}}"#, foreign.path().display());
        let unrelated = foreign.file("unrelated", "one");
        m.receive(jsondoc::parse(&changed).unwrap(), &mut w).unwrap();
        assert_eq!(sent(&mut w, "list"), 0);
        refuse(&mut m, &mut w, kind, &foreign.join("undone"));
        std::fs::rename(unrelated, foreign.join("renamed")).unwrap();
        m.receive(jsondoc::parse(&changed).unwrap(), &mut w).unwrap();

        press(&mut m, &mut w, "Down");
        let cursor = m.cursor;
        let lists = sent(&mut w, "list");
        if lists > 0 {
            m.receive(jsondoc::parse(r#"{"t":"listed","n":2}"#).unwrap(), &mut w).unwrap();
            m.receive(jsondoc::parse(r#"{"t":"rows","start":0,"rows":[{"n":"folder","d":true},{"n":"file"}]}"#).unwrap(), &mut w).unwrap();
        }
        assert_eq!(m.error, format!("rename: {LOOK}"));
        wire::finish(w, reader);
        (kind, lists, cursor, m.selected.contains(&0))
    });
    assert_eq!(outcomes, [("rename-stranded", 0, 1, true), ("rename-kept", 0, 1, true)]);
}

#[test]
fn a_late_undo_refusal_for_the_return_folder_keeps_trash_open_and_navigation_alive() {
    let outcomes = ["rename-stranded", "rename-kept"].map(|kind| {
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "default");
        let return_path = m.path.clone();
        actions::act(&mut m, "undo", &mut w).unwrap();
        actions::act(&mut m, "openTrash", &mut w).unwrap();
        m.receive(
            jsondoc::parse(
                r#"{"t":"trashbrowse","id":1,"op":"list","ok":true,"total":2,"start":0,"rows":[{"uri":"trash:///a.txt","original":"/tmp/a.txt","size":1,"deleted":"2025-06-14T09:30:00","directory":false,"icon":"text-plain"},{"uri":"trash:///b.txt","original":"/tmp/b.txt","size":1,"deleted":"2025-06-14T09:30:00","directory":false,"icon":"text-plain"}]}"#,
            )
            .unwrap(),
            &mut w,
        )
        .unwrap();
        assert!(m.prompts.trash.is_some());
        assert_eq!(m.total, 2);
        let _ = sent(&mut w, "list");

        refuse(&mut m, &mut w, kind, &return_path.join("original"));
        press(&mut m, &mut w, "Down");
        let lists = sent(&mut w, "list");
        let pending = m.pending.is_some();
        let cursor = m.cursor;
        if lists > 0 {
            m.receive(jsondoc::parse(r#"{"t":"listed","n":2}"#).unwrap(), &mut w).unwrap();
        }
        let trash_open = m.prompts.trash.is_some();
        assert_eq!(m.error, format!("rename: {LOOK}"));
        wire::finish(w, reader);
        (kind, lists, pending, cursor, trash_open)
    });
    assert_eq!(
        outcomes,
        [
            ("rename-stranded", 0, false, 1, true),
            ("rename-kept", 0, false, 1, true),
        ]
    );
}

#[test]
fn a_late_undo_refusal_keeps_settled_find_and_navigation_alive() {
    for contents in [false, true] {
        for kind in ["rename-stranded", "rename-kept"] {
            let (mut w, reader) = wire::echo_wire();
            let mut m = listing(&mut w, "default");
            let root = m.path.clone();
            m.find.mode = contents;
            crate::tui::contents::start(&mut m, "needle".into(), root.clone(), &mut w).unwrap();
            let _ = sent(&mut w, "searchopen");
            let _ = sent(&mut w, "searchquery");
            let _ = sent(&mut w, "searchcontents");
            if contents {
                let root_json = flea::json::escape(&flea::bytename::path_text(&root));
                m.receive(
                    jsondoc::parse(&format!(
                        r#"{{"t":"listed","gen":1,"listing":1,"path":"{root_json}","n":2}}"#
                    ))
                    .unwrap(),
                    &mut w,
                )
                .unwrap();
                m.receive(
                    jsondoc::parse(
                        r#"{"t":"contentsmatches","gen":1,"listing":1,"start":0,"matches":[{"row":0,"path":"a.txt","pathBytes":"612e747874","lineNo":1,"line":"needle","operable":true},{"row":1,"path":"b.txt","pathBytes":"622e747874","lineNo":1,"line":"needle","operable":true}]}"#,
                    )
                    .unwrap(),
                    &mut w,
                )
                .unwrap();
                m.receive(
                    jsondoc::parse(
                        r#"{"t":"rows","gen":1,"listing":1,"start":0,"rows":[{"n":"a.txt"},{"n":"b.txt"}]}"#,
                    )
                    .unwrap(),
                    &mut w,
                )
                .unwrap();
                m.receive(
                    jsondoc::parse(
                        r#"{"t":"searched","gen":1,"n":2,"scanned":2,"ms":1,"cancelled":false,"walking":false}"#,
                    )
                    .unwrap(),
                    &mut w,
                )
                .unwrap();
            } else {
                m.receive(jsondoc::parse(r#"{"t":"listed","gen":1,"n":2}"#).unwrap(), &mut w)
                    .unwrap();
                m.receive(
                    jsondoc::parse(r#"{"t":"rows","gen":1,"start":0,"rows":[{"n":"a.txt"},{"n":"b.txt"}]}"#)
                        .unwrap(),
                    &mut w,
                )
                .unwrap();
                m.receive(
                    jsondoc::parse(
                        r#"{"t":"searched","gen":1,"n":2,"scanned":2,"ms":1,"cancelled":false,"walking":false}"#,
                    )
                    .unwrap(),
                    &mut w,
                )
                .unwrap();
            }
            assert!(m.find.active.is_some(), "contents={contents}");
            assert!(!m.find.waiting, "contents={contents}");
            assert_eq!(m.total, 2, "contents={contents}");
            let _ = drain(&mut w);

            actions::act(&mut m, "undo", &mut w).unwrap();
            refuse(&mut m, &mut w, kind, &root.join("original"));
            press(&mut m, &mut w, "Down");

            let lines = drain(&mut w);
            let count = |command| lines.iter().filter(|line| text(line, "c") == command).count();
            assert_eq!(
                (
                    count("searchopen"),
                    count("searchquery"),
                    count("searchcontents"),
                    count("list"),
                    m.find.waiting,
                    m.cursor,
                ),
                (0, 0, 0, 0, false, 1),
                "contents={contents} kind={kind}"
            );
            assert_eq!(m.error, format!("rename: {LOOK}"));
            wire::finish(w, reader);
        }
    }
}

// The refusal as the backend really words it for a new spelling of one file with two names.
#[test]
fn a_case_rename_that_nfs_cannot_confirm_closes_the_editor() {
    use crate::backend::{iomount, mountinfo, opsreq::destdir::test_hook, proto, renamecompat};
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let dir = TestDir::new("tui-rename-case");
    let file = dir.file("file.txt", "old");
    std::fs::hard_link(&file, dir.join("FILE.txt")).unwrap();
    let mut editor = Editor::rename("file.txt".into(), file.clone(), false).unwrap();
    editor.replace("FILE.txt".into());
    m.editor = Some(editor);
    press(&mut m, &mut w, "Return");
    assert_eq!(sent(&mut w, "rename"), 1);
    let device = mountinfo::dev_majmin(std::os::unix::fs::MetadataExt::dev(&file.metadata().unwrap()));
    let _mount = iomount::test_hold_body(format!("1 0 {device} / / rw - nfs4 nas:/ rw\n"));
    let newer = file.clone();
    test_hook::after_check(&dir.join("file.asked"), 1, move || {
        std::fs::remove_file(&newer).unwrap();
        std::fs::write(&newer, "newer").unwrap();
    });
    renamecompat::test_force_fallback(true);
    let refused = renamecompat::rename_path(&file, &dir.join("FILE.txt")).unwrap_err();
    m.receive(jsondoc::parse(&proto::error_line(&refused)).unwrap(), &mut w).unwrap();
    assert!(m.editor.is_none(), "{refused:?}");
    assert!(m.error.contains(".flea-case-") && m.error.ends_with(LOOK), "{}", m.error);
    assert_eq!(sent(&mut w, "list"), 1);
    wire::finish(w, reader);
}
