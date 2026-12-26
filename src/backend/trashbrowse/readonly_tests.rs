// Issue 878, reported by IHosseini083: a trashed folder holding a read-only folder, through the browser's own requests.
use super::*;
use std::os::unix::fs::PermissionsExt;

const LISTED: &str = "data/Trash/files/rotest";

fn set(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}
fn names(folder: PathBuf) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}
fn request(session: &mut Session, op: &str, fields: &str) -> String {
    session.handle(&format!(
        r#"{{"c":"trashbrowse","op":"{op}","id":1{fields}}}"#
    ))
}
// The report's own tree, and a session that has listed it.
fn trashed(home: &Path) -> Session {
    let file = write(home, &format!("{LISTED}/sub/f"), b"x\n");
    set(&file, 0o644);
    set(&write(home, &format!("{LISTED}/sub/locked"), b"x\n"), 0o444);
    write(
        home,
        "data/Trash/info/rotest.trashinfo",
        b"[Trash Info]\nPath=/original/rotest\nDeletionDate=2026-10-18T09:00:00\n",
    );
    set(&home.join(LISTED).join("sub"), 0o555);
    let mut session = Session {
        scratch: home.join("run"),
        ..Session::default()
    };
    let listed = request(&mut session, "list", "");
    assert_eq!(field_usize(&listed, "total"), Some(1), "{listed}");
    session
}
fn selection(session: &Session) -> String {
    let current = detail(&session.items[0]).unwrap();
    format!(
        r#","uris":["{}"],"identities":["{}"]"#,
        session.items[0].uri,
        escape(&selection_identity(&current))
    )
}
fn assert_emptied(home: &Path, session: &mut Session, target: &str) {
    let prepared = request(session, "prepare", target);
    assert!(field_bool(&prepared, "ok"), "{prepared}");
    let token = field_usize(&prepared, "token").unwrap();
    let deleted = request(session, "delete", &format!(r#","token":{token}"#));
    assert!(field_bool(&deleted, "ok"), "{deleted}");
    let counts = ["done", "failed", "leftover"].map(|key| field_usize(&deleted, key).unwrap());
    assert_eq!(counts, [1, 0, 0], "{deleted}");
    for folder in ["data/Trash/files", "data/Trash/info", "state/flea/recovery"] {
        let left = names(home.join(folder));
        assert!(left.is_empty(), "{folder} still holds {left:?}");
    }
}

#[test]
fn delete_permanently_removes_a_folder_holding_a_read_only_folder() {
    let test = concat!(
        module_path!(),
        "::delete_permanently_removes_a_folder_holding_a_read_only_folder"
    );
    let Some(home) = private_home("878-delete", test) else {
        return;
    };
    let mut session = trashed(&home);
    let target = selection(&session);
    assert_emptied(&home, &mut session, &target);
}

#[test]
fn empty_trash_removes_read_only_folders_it_listed_and_left_out() {
    let test = concat!(
        module_path!(),
        "::empty_trash_removes_read_only_folders_it_listed_and_left_out"
    );
    let Some(home) = private_home("878-empty", test) else {
        return;
    };
    let mut session = trashed(&home);
    // An entry with no record is left out of the listing, and the sweep removes it as an ordinary path.
    let left_out = write(&home, "data/Trash/files/no record/sub/f", b"x\n");
    set(left_out.parent().unwrap(), 0o555);
    set(left_out.parent().unwrap().parent().unwrap(), 0o555);
    assert_emptied(&home, &mut session, r#","all":true,"emptyTrash":true"#);
}

#[test]
fn a_folder_the_owner_cannot_read_refuses_the_confirmation_and_changes_nothing() {
    let test = concat!(
        module_path!(),
        "::a_folder_the_owner_cannot_read_refuses_the_confirmation_and_changes_nothing"
    );
    let Some(home) = private_home("878-unreadable", test) else {
        return;
    };
    let mut session = trashed(&home);
    let sub = home.join(LISTED).join("sub");
    for mode in [0o400, 0o000] {
        set(&sub, mode);
        let target = selection(&session);
        for target in [target.as_str(), r#","all":true,"emptyTrash":true"#] {
            let refused = request(&mut session, "prepare", target);
            assert!(!field_bool(&refused, "ok"), "{mode:o}: {refused}");
            assert!(session.confirmation.is_none());
            assert_eq!(sub.metadata().unwrap().permissions().mode() & 0o7777, mode);
        }
    }
    set(&sub, 0o555);
    assert_eq!(names(sub).len(), 2);
    let target = selection(&session);
    assert_emptied(&home, &mut session, &target);
}
