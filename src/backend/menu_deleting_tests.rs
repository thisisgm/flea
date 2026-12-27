use super::*;
use crate::backend::menu_actions::remote::test_seams::HoldGuard;
use crate::backend::testdir::TestDir;
use std::sync::mpsc::Receiver;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(5);
const CHILD: &str = "FLEA_TEST_MENU_DELETE_ROOT";

/// Runs `name` again with its recovery records inside a marked folder, and hands that folder to the second run.
fn isolated(name: &str) -> Option<PathBuf> {
    if let Some(root) = std::env::var_os(CHILD) {
        let root = PathBuf::from(root);
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        return Some(root);
    }
    let root = TestDir::new("menu-deleting");
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{}::{name}", module_path!().split_once("::").unwrap().1), "--nocapture"])
        .env(CHILD, root.path())
        .env("XDG_STATE_HOME", root.dir("state"))
        .status()
        .unwrap();
    assert!(result.success(), "{name} failed in its own folder");
    None
}

fn reply(rx: &Receiver<OpMsg>, op: &str, id: usize) -> String {
    loop {
        let line = match rx.recv_timeout(WAIT).unwrap_or_else(|_| panic!("no answer to {op} {id}")) {
            OpMsg::Meta { line } | OpMsg::MenuDeleteDone { line } => line,
            _ => continue,
        };
        if field_usize(&line, "id") == Some(id) && field_str(&line, "op").as_deref() == Some(op) {
            return line;
        }
    }
}

fn ask(menu: &MenuActions, rx: &Receiver<OpMsg>, op: &str, id: usize, paths: Vec<String>) -> String {
    menu.request(format!(r#"{{"c":"menuaction","op":"{op}","id":{id}}}"#), paths, None);
    reply(rx, op, id)
}

/// `count` files under menu 20, their delete confirmed and held before its first item.
fn held_delete(
    root: &Path,
    count: usize,
    menu: &MenuActions,
    rx: &Receiver<OpMsg>,
) -> (Vec<PathBuf>, HoldGuard, std::sync::mpsc::Sender<()>) {
    let folder = root.join(format!("files-{count}"));
    std::fs::create_dir(&folder).unwrap();
    let files: Vec<_> = (0..count).map(|at| folder.join(format!("{at:03}"))).collect();
    for file in &files {
        std::fs::write(file, "payload").unwrap();
    }
    let names = files.iter().map(|file| file.to_string_lossy().into()).collect();
    assert!(field_bool(&ask(menu, rx, "snapshot", 20, names), "ok"));
    let token = field_usize(&ask(menu, rx, "prepareDelete", 20, vec![]), "token").unwrap();
    let (hold, _, started, release) = HoldGuard::install(files[0].clone(), None);
    let line = format!(r#"{{"c":"menuaction","op":"delete","id":20,"token":{token}}}"#);
    assert!(menu.request(line, vec![], None));
    started.recv_timeout(WAIT).expect("the delete started");
    (files, hold, release)
}

#[test]
fn another_menu_opened_and_closed_never_stops_a_running_delete() {
    let Some(root) = isolated("another_menu_opened_and_closed_never_stops_a_running_delete") else {
        return;
    };
    let other = root.join("other");
    std::fs::write(&other, "kept").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);
    // One by one, and in confirmed batches.
    for count in [3, 80] {
        let (files, _hold, release) = held_delete(&root, count, &menu, &rx);
        // The worker is free, or this answer would wait for the delete.
        let shown = ask(&menu, &rx, "snapshot", 21, vec![other.to_string_lossy().into()]);
        assert!(field_bool(&shown, "ok"), "{shown}");
        assert!(field_bool(&ask(&menu, &rx, "close", 21, vec![]), "ok"));
        release.send(()).unwrap();
        let done = reply(&rx, "delete", 20);
        assert_eq!(field_usize(&done, "deleted"), Some(count), "{done}");
        assert!(done.contains(r#""cancelled":false"#), "{done}");
        assert!(files.iter().all(|file| !file.exists()));
    }
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "kept");
}

#[test]
fn closing_the_deletes_own_menu_stops_it_even_under_another_menu() {
    let Some(root) = isolated("closing_the_deletes_own_menu_stops_it_even_under_another_menu") else {
        return;
    };
    let other = root.join("other");
    std::fs::write(&other, "kept").unwrap();
    for (count, covered) in [(3, false), (4, true)] {
        let (tx, rx) = std::sync::mpsc::channel();
        let menu = MenuActions::new(tx);
        let (files, _hold, release) = held_delete(&root, count, &menu, &rx);
        if covered {
            let shown = ask(&menu, &rx, "snapshot", 21, vec![other.to_string_lossy().into()]);
            assert!(field_bool(&shown, "ok"), "{shown}");
        }
        assert!(field_bool(&ask(&menu, &rx, "close", 20, vec![]), "ok"));
        release.send(()).unwrap();
        let done = reply(&rx, "delete", 20);
        assert!(done.contains(r#""deleted":0"#) && done.contains(r#""cancelled":true"#), "{done}");
        assert!(files.iter().all(|file| file.is_file()));
    }
}

#[test]
fn a_closed_review_card_leaves_nothing_to_confirm() {
    let root = TestDir::new("menu-review-closed");
    let file = root.file("kept", "kept");
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);
    assert!(field_bool(&ask(&menu, &rx, "snapshot", 20, vec![file.to_string_lossy().into()]), "ok"));
    let token = field_usize(&ask(&menu, &rx, "prepareDelete", 20, vec![]), "token").unwrap();
    assert!(field_bool(&ask(&menu, &rx, "close", 20, vec![]), "ok"));
    menu.request(format!(r#"{{"c":"menuaction","op":"delete","id":20,"token":{token}}}"#), vec![], None);
    let done = reply(&rx, "delete", 20);
    assert!(!field_bool(&done, "ok") && done.contains(SELECTION_CHANGED), "{done}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
}
