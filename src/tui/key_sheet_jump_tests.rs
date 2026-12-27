use super::*;
use crate::tui::{actions, editor::Editor, input::Decoder, render::frame_tests::model, wire::{echo_wire, finish}};

#[test]
fn every_printed_jump_key_works_from_terminal_bytes() {
    let map = Map::load();
    let row = ROWS.iter().find(|row| row.1 == ["jumpTo"]).unwrap();
    let folder = crate::backend::testdir::TestDir::new("tui-jump-keys");
    folder.dir("A");
    for preset in ["default", "vim", "mac", "windows", "commander", "yazi"] {
        let printed = spelling(&map, preset, row);
        assert_eq!(printed, if preset == "yazi" { "ctrl-j" } else { "; / ctrl-j" });
        for bytes in [b"\n".as_slice(), b"\x1b[106;5u", b"\x1b[27;5;106~", b";", b"\r", b"\x1b[13u"] {
            let key = Decoder::default().feed(bytes, false).pop().unwrap();
            let (mut wire, reader) = echo_wire();
            let mut m = model();
            m.preset = preset.into();
            m.path = folder.path().into();
            m.cursor = 0;
            actions::key(&mut m, &key, &map, &mut wire).unwrap();
            let should_jump = match bytes {
                b"\n" | b"\x1b[106;5u" | b"\x1b[27;5;106~" => true,
                b";" => printed.contains(';'),
                _ => {
                    let return_action = if preset == "mac" { "rename" } else { "open" };
                    assert_eq!(map.action(&key, preset), return_action);
                    false
                }
            };
            assert_eq!(m.editor.as_ref().is_some_and(|ed| ed.kind == "jump"), should_jump, "{preset}: {bytes:?}");
            finish(wire, reader);
        }
    }
}

#[test]
fn legacy_lf_and_cr_still_commit_an_editor() {
    let map = Map::load();
    let (mut wire, reader) = echo_wire();
    let mut m = model();
    for (bytes, stays_open) in [
        (b"\n".as_slice(), false), (b"\r", false), (b"\x1b[13u", false),
        (b"\x1b[106;5u", true), (b"\x1b[27;5;106~", true),
    ] {
        m.editor = Some(Editor::new("filter", "notes".into(), m.path.clone()));
        let key = Decoder::default().feed(bytes, false).pop().unwrap();
        actions::key(&mut m, &key, &map, &mut wire).unwrap();
        assert_eq!(m.editor.is_some(), stays_open, "{bytes:?}");
    }
    finish(wire, reader);
}
