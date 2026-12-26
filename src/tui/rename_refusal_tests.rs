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

const LOOK: &str = "the server could not confirm this rename, so look at both names";

fn press(m: &mut Model, w: &mut Wire, name: &str) {
    actions::key(m, &Key::named(name, ""), &Map::load(), w).unwrap();
}
fn refuse(m: &mut Model, w: &mut Wire, kind: &str) {
    let line = format!(r#"{{"t":"error","where":"{kind}","path":"/listing/file","msg":"{LOOK}"}}"#);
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
        let mut editor = Editor::rename("file".into(), dir.file("file", "one"), false).unwrap();
        editor.replace("new".into());
        m.editor = Some(editor);
        press(&mut m, &mut w, "Return");
        assert_eq!(sent(&mut w, "rename"), 1);
        refuse(&mut m, &mut w, kind);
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
        refuse(&mut m, &mut w, kind);
        assert!(m.bulk.is_none() && m.menu_action.is_empty(), "{kind}");
        over(&mut m, &mut w);
        wire::finish(w, reader);
    }
}
