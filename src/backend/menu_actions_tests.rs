use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::symlink;
pub(super) const CHANGED: &str = "Selected items changed; reopen the menu.";

// A menu whose worker never runs: no scheduling luck decides what stays queued.
pub(super) fn unstarted_menu() -> (MenuActions, std::sync::mpsc::Receiver<OpMsg>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions {
        slot: Arc::new(MenuSlot::default()),
        catalogue: Arc::new(MenuSlot::default()),
        replies: tx,
        snapshot: Arc::new(Mutex::new(Snapshot::default())),
        cancellation: Mutex::new(Cancellation::default()),
        deleting: Mutex::default(),
        cancel_wake: remote::CancelWake::default(),
        registry: Registry::default(),
        catalogue_registry: Registry::default(),
        requested_id: AtomicUsize::new(0),
        restoration: Arc::new(Mutex::new((0, Vec::new()))),
    };
    (menu, rx)
}

#[test]
fn a_queued_snapshot_yields_its_slot_to_a_newer_snapshot() {
    let (menu, rx) = unstarted_menu();
    let line = |id: usize| format!(r#"{{"c":"menuaction","op":"snapshot","id":{}}}"#, id);
    assert!(menu.request(line(41), vec![], None));
    assert!(menu.request(line(42), vec![], None),
        "a reopen during its own snapshot must not refuse while that snapshot is still queued");
    match rx.try_recv().expect("the displaced snapshot must still be answered") {
        OpMsg::Meta { line } => assert!(field_usize(&line, "id") == Some(41) && field_bool(&line, "cancelled")),
        _ => panic!("a displaced snapshot is answered as Meta"),
    }
    let queued = menu.slot.take().expect("the newer snapshot must hold the slot");
    assert_eq!(field_usize(&queued.0, "id"), Some(42), "the older snapshot must be displaced and answered, never run");
    menu.slot.close();
    assert!(menu.slot.take().is_none());
}

#[test]
fn queued_work_is_never_displaced_by_a_snapshot() {
    let (menu, rx) = unstarted_menu();
    let activate = r#"{"c":"menuaction","op":"activate","id":7,"action":"pasteAs:pasteLink"}"#.to_string();
    assert!(menu.request(activate, vec![], None));
    assert!(!menu.request(r#"{"c":"menuaction","op":"snapshot","id":8}"#.to_string(), vec![], None),
        "work must keep its slot; only the refusal may answer");
    match rx.try_recv().expect("the refusal must still answer rather than hang") {
        OpMsg::Meta { line } => {
            assert_eq!(field_usize(&line, "id"), Some(8));
            assert!(!field_bool(&line, "ok") && line.contains("still running"));
        }
        _ => panic!("a refusal must arrive as Meta"),
    }
    let queued = menu.slot.take().expect("the activate must still be queued");
    assert_eq!(field_usize(&queued.0, "id"), Some(7));
}

#[test]
fn a_reopened_snapshot_is_answered_end_to_end() {
    let sandbox = TestDir::new("menu-resnapshot");
    let path = sandbox.file("item", "body");
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);
    let line = |id: usize| format!(r#"{{"c":"menuaction","op":"snapshot","id":{}}}"#, id);
    let paths = vec![path.to_string_lossy().into_owned()];
    assert!(menu.request(line(41), paths.clone(), None));
    assert!(menu.request(line(42), paths, None));
    // At most two replies are owed; the reopened snapshot's answer must be among them.
    let mut saw42 = false;
    for _ in 0..2 {
        let reply = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("a snapshot reply");
        if let OpMsg::Meta { line } = reply
            && field_usize(&line, "id") == Some(42) && field_bool(&line, "ok") {
                saw42 = true;
                break;
            }
    }
    assert!(saw42, "the reopened snapshot must still be answered");
}
#[test]
fn cancellation_at_publication_cannot_resurrect_a_closed_snapshot() {
    let published = Mutex::new(Snapshot::default());
    let old = Cancellation::default();
    let previously_checked = old.check().is_ok();
    old.next();
    if previously_checked { *published.lock().unwrap() = Snapshot { id: 3, ..Snapshot::default() }; }
    assert_eq!(published.lock().unwrap().id, 3, "the former check-before-lock ordering resurrects the snapshot");

    *published.lock().unwrap() = Snapshot::default();
    let current = Cancellation::default();
    let guard = published.lock().unwrap();
    current.next();
    publish_snapshot(guard, Snapshot { id: 3, ..Snapshot::default() }, &current);
    assert_eq!(published.lock().unwrap().id, 0, "publication must recheck the cancelled generation under its lock");
}

#[test]
fn deletion_confirmation_is_replaced_consumed_and_closed() {
    let d = TestDir::new("menu-delete-token");
    let path = d.file("item", "preserved");
    let item = Selected::inspect(path.to_str().unwrap()).unwrap();
    let prepare = || Arc::new(super::super::menudelete::Review::prepare(std::slice::from_ref(&item), d.path(), &Cancellation::default()).unwrap());
    let old = prepare();
    let current = prepare();
    assert_ne!(old.token, current.token);
    let mut snapshot = Snapshot { id: 4, items: vec![item.clone()], deletion: Some(current.clone()), ..Snapshot::default() };
    assert!(snapshot.take_deletion(old.token).is_err());
    assert!(snapshot.deletion.is_none(), "a refused confirmation cannot be retried as a different token");
    snapshot.deletion = Some(current.clone());
    assert!(snapshot.take_deletion(current.token).is_ok());
    assert!(snapshot.take_deletion(current.token).is_err());
    snapshot.deletion = Some(prepare());
    snapshot.handle(r#"{"op":"close","id":4}"#, vec![]);
    assert!(snapshot.deletion.is_none());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "preserved");
}

#[test]
fn deletion_refresh_requires_a_new_token_for_replacements_and_descendants() {
    let d = TestDir::new("menu-delete-refresh");
    let path = d.file("item", "original");
    let folder = d.dir("folder");
    let mut snapshot = Snapshot::default();
    let paths = vec![path.to_string_lossy().into(), folder.to_string_lossy().into()];
    snapshot.handle(r#"{"op":"snapshot","id":5}"#, paths);
    let first = snapshot.handle(r#"{"op":"prepareDelete","id":5}"#, vec![]);
    let old_token = field_usize(&first, "token").unwrap();
    d.file("folder/new", "new child");
    let check = format!(r#"{{"op":"checkDelete","id":5,"token":{}}}"#, old_token);
    assert!(snapshot.handle(&check, vec![]).contains(r#""valid":false"#));
    assert!(path.is_absolute() && path.starts_with(d.path()) && d.path().join(".flea-test-sandbox").is_file());
    std::fs::rename(&path, d.join("original-moved")).unwrap();
    d.file("item", "replacement");
    d.file("unrelated", "preserved");
    let fresh = snapshot.handle(r#"{"op":"refreshDelete","id":5}"#, vec![]);
    assert!(fresh.contains(r#""ok":true"#), "{fresh}");
    assert_eq!(field_usize(&fresh, "count"), Some(2));
    assert_ne!(field_usize(&fresh, "token"), Some(old_token));
    assert_eq!(snapshot.items.len(), 2, "unrelated arrivals never widen the confirmation");
    assert!(snapshot.items.iter().all(|item| item.current().is_ok()));
    assert!(snapshot.take_deletion(old_token).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "replacement");
}

#[test]
fn completed_deletion_reselection_rejects_replacements_after_close() {
    let d = TestDir::new("menu-delete-reselection");
    let path = d.file("item", "original");
    let kept = d.file("kept", "survivor");
    let (tx, _rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);
    *menu.restoration.lock().unwrap() = (8, vec![Selected::inspect(path.to_str().unwrap()).unwrap(), Selected::inspect(kept.to_str().unwrap()).unwrap()]);
    assert!(path.is_absolute() && path.starts_with(d.path()) && d.path().join(".flea-test-sandbox").is_file());
    std::fs::rename(&path, d.join("moved")).unwrap();
    d.file("item", "replacement");
    menu.request(r#"{"op":"close","id":8}"#.into(), vec![], None);
    let mut matches = vec![(path.to_str().unwrap(), 0), (kept.to_str().unwrap(), 1)];
    menu.retain_survivors(8, &mut matches).unwrap();
    assert_eq!(matches, vec![(kept.to_str().unwrap(), 1)]);
    assert!(menu.retain_survivors(9, &mut matches).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "replacement");
}

#[test]
fn snapshot_rejects_replaced_items_and_stale_request_ids() {
    let sandbox = TestDir::new("menu-snapshot");
    let path = sandbox.file("item", "original");
    let mut snapshot = Snapshot::default();
    assert!(snapshot.handle(r#"{"op":"snapshot","id":3}"#, vec![path.to_string_lossy().into()]).contains(r#""ok":true"#));
    assert!(snapshot.handle(r#"{"op":"activate","id":3,"action":"addFavourite"}"#, vec![]).contains(&format!(r#""paths":["{}"]"#, path.display())));
    assert!(snapshot.handle(r#"{"op":"validate","id":2}"#, vec![]).contains(crate::backend::menu_actions::SELECTION_CHANGED));
    let moved = sandbox.join("old");
    assert!(path.is_absolute() && path.starts_with(sandbox.path()) && moved.starts_with(sandbox.path()));
    std::fs::rename(&path, moved).unwrap();
    sandbox.file("item", "replacement");
    assert!(snapshot.handle(r#"{"op":"validate","id":3}"#, vec![]).contains("Selected item changed"));
    assert!(snapshot.handle(r#"{"op":"activate","id":3,"action":"addFavourite"}"#, vec![]).contains("Selected item changed"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "replacement");
}
#[test]
fn create_file_refuses_collisions_traversal_and_symlinks() {
    let sandbox = TestDir::new("menu-newfile");
    let (path, identity) = create_file(sandbox.path(), "New File").unwrap();
    let meta = path.symlink_metadata().unwrap();
    assert_eq!(meta.len(), 0);
    assert_eq!(super::super::undo::ItemIdentity::record(&meta), identity);
    assert!(create_file(sandbox.path(), "New File").is_err());
    assert!(create_file(sandbox.path(), "../escape").is_err());
    assert!(create_file(sandbox.path(), "").is_err());
    assert!(create_file(Path::new("relative"), "file").is_err());
    symlink(sandbox.join("absent"), sandbox.join("link")).unwrap();
    assert!(create_file(sandbox.path(), "link").is_err());
    assert!(!sandbox.join("absent").exists());
}
#[test]
fn cursor_provider_actions_validate_the_cursor_outside_the_marked_selection() {
    let sandbox = TestDir::new("menu-provider-cursor");
    let destination = sandbox.dir("Dropbox");
    let marked = sandbox.file("Dropbox/marked", "marked");
    let cursor = sandbox.file("Dropbox/cursor", "original");
    let mut snapshot = Snapshot::default();
    let reply = snapshot.handle_request(r#"{"op":"snapshot","id":11}"#, vec![marked.to_string_lossy().into()],
        cursor.to_str(), &Registry::default(), &Cancellation::default());
    assert!(crate::json::field_bool(&reply, "ok"));
    assert_eq!(snapshot.items.len(), 1);
    assert_eq!(snapshot.items[0].path, marked);
    let capture = format!(r#"{{"op":"providerDestination","id":11,"dest":"{}"}}"#, escape(destination.to_str().unwrap()));
    assert!(crate::json::field_bool(&snapshot.handle(&capture, vec![]), "ok"));
    for action in ["taildrop:peer", "sharelink"] {
        let activate = format!(r#"{{"op":"activate","id":11,"action":"{}","dest":"{}"}}"#, action, escape(destination.to_str().unwrap()));
        let reply = snapshot.handle(&activate, vec![]);
        assert!(crate::json::field_bool(&reply, "ok"), "{}", reply);
        assert_eq!(crate::json::field_str_array(&reply, "paths"), vec![cursor.to_string_lossy().into_owned()]);
    }
    sandbox.assert_contains(&cursor);
    std::fs::rename(&cursor, sandbox.join("original-cursor")).unwrap();
    sandbox.file("Dropbox/cursor", "replacement");
    for action in ["taildrop:peer", "sharelink"] {
        let activate = format!(r#"{{"op":"activate","id":11,"action":"{}","dest":"{}"}}"#, action, escape(destination.to_str().unwrap()));
        let reply = snapshot.handle(&activate, vec![]);
        assert!(!crate::json::field_bool(&reply, "ok"));
        assert!(reply.contains("Selected item changed"));
        assert!(crate::json::field_str_array(&reply, "paths").is_empty());
    }
    snapshot.handle(r#"{"op":"snapshot","id":12}"#, vec![marked.to_string_lossy().into()]);
    assert!(snapshot.handle(r#"{"op":"activate","id":12,"action":"taildrop:peer"}"#, vec![]).contains("The item under the cursor changed; reopen the menu."));
    assert_eq!(std::fs::read_to_string(marked).unwrap(), "marked");
    assert_eq!(std::fs::read_to_string(cursor).unwrap(), "replacement");
}
// The menu spells a submenu action as "localsend:<peer>"; both selected paths must survive, in order.
#[test]
fn local_send_keeps_every_selected_path_for_a_submenu_peer_action() {
    let sandbox = TestDir::new("menu-localsend-paths");
    sandbox.dir("list");
    let marked = sandbox.file("list/marked", "marked");
    let cursor = sandbox.file("list/cursor", "cursor");
    let mut snapshot = Snapshot::default();
    snapshot.handle_request(r#"{"op":"snapshot","id":21}"#,
        vec![marked.to_string_lossy().into(), cursor.to_string_lossy().into()],
        cursor.to_str(), &Registry::default(), &Cancellation::default());
    let reply = snapshot.handle(r#"{"op":"activate","id":21,"action":"localsend:Fixture Phone"}"#, vec![]);
    assert!(crate::json::field_bool(&reply, "ok"), "{}", reply);
    assert_eq!(crate::json::field_str_array(&reply, "paths"),
        vec![marked.to_string_lossy().into_owned(), cursor.to_string_lossy().into_owned()]);
}
#[test]
fn provider_activation_refuses_a_replaced_account_directory() {
    let sandbox = TestDir::new("menu-provider-destination");
    let source = sandbox.file("source", "keep");
    let destination = sandbox.dir("Dropbox");
    let mut snapshot = Snapshot::default();
    snapshot.handle(r#"{"op":"snapshot","id":10}"#, vec![source.to_string_lossy().into()]);
    let capture = format!(r#"{{"op":"providerDestination","id":10,"dest":"{}"}}"#, escape(destination.to_str().unwrap()));
    assert!(crate::json::field_bool(&snapshot.handle(&capture, vec![]), "ok"));
    let activate = format!(r#"{{"op":"activate","id":10,"action":"dropbox","dest":"{}"}}"#, escape(destination.to_str().unwrap()));
    assert!(crate::json::field_bool(&snapshot.handle(&activate, vec![]), "ok"));
    assert!(snapshot.provider_transfer);
    sandbox.assert_contains(&destination);
    std::fs::rename(&destination, sandbox.join("original-dropbox")).unwrap();
    sandbox.dir("Dropbox");
    assert!(snapshot.handle(&activate, vec![]).contains("Dropbox account folder changed"));
    assert_eq!(std::fs::read_to_string(source).unwrap(), "keep");
    assert!(!destination.join("source").exists());
}
#[test]
fn properties_describe_the_link_itself_and_close_expires_selection() {
    let sandbox = TestDir::new("menu-link");
    let target = sandbox.file("target", "body");
    let link = sandbox.join("link");
    symlink(&target, &link).unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.handle(r#"{"op":"snapshot","id":9}"#, vec![link.to_string_lossy().into()]);
    let line = snapshot.handle(r#"{"op":"properties","id":9}"#, vec![]);
    assert!(line.contains(r#""symlink":true"#));
    assert_eq!(field_str(&line, "target"), Some(target.to_string_lossy().into()));
    snapshot.handle(r#"{"op":"close","id":9}"#, vec![]);
    assert!(snapshot.handle(r#"{"op":"properties","id":9}"#, vec![]).contains(crate::backend::menu_actions::SELECTION_CHANGED));
}
#[test]
fn properties_carry_a_jpeg_s_photo_facts_and_a_plain_file_carries_none() {
    let sandbox = TestDir::new("menu-photo");
    // FFD8, APP1 "Exif\0\0" whose IFD0 holds one Model of "R6", then EOI.
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x22];
    jpeg.extend_from_slice(b"Exif\0\0II*\0\x08\0\0\0\x01\0\x10\x01\x02\0\x03\0\0\0R6\0\0\0\0\0\0\xFF\xD9");
    let photo = sandbox.file("shot.jpg", "");
    std::fs::write(&photo, jpeg).unwrap();
    let plain = sandbox.file("notes.txt", "body");
    let mut snapshot = Snapshot::default();
    snapshot.handle(r#"{"op":"snapshot","id":4}"#, vec![photo.to_string_lossy().into()]);
    assert!(snapshot.handle(r#"{"op":"properties","id":4}"#, vec![]).contains(r#""photo":{"model":"R6"}"#));
    snapshot.handle(r#"{"op":"snapshot","id":5}"#, vec![plain.to_string_lossy().into()]);
    assert!(snapshot.handle(r#"{"op":"properties","id":5}"#, vec![]).contains(r#""photo":null"#));
}
