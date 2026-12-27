use super::*;
use crate::backend::permissions::{self, BatchError};
use std::{
    os::unix::fs::PermissionsExt,
    sync::atomic::{AtomicI64, Ordering},
};

fn poll_before_or_after_publication(observed: bool) {
    let mut l = Loop::new("contents-first-poll");
    let mtime = Arc::new(AtomicI64::new(1));
    let sampled = Arc::clone(&mtime);
    l.poller = crate::backend::watchpoll::Poller::with_interval(
        l.tx.clone(),
        Arc::new(|_, _| Some("network")),
        Arc::new(move |_| sampled.load(Ordering::Relaxed)),
        EVENT_DEADLINE * 6,
    );
    let root = l.dir.dir("scope");
    l.dir.file("scope/hit.txt", "needle before\n");
    assert!(l.request(&list(&root)) == Control::Continue);
    assert!(l.said().contains(r#""t":"listed""#));
    l.poller.test_finish_round();

    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    l.dir.file("scope/server.txt", "needle new\n");
    mtime.store(2, Ordering::Relaxed);
    let poll = |l: &mut Loop| {
        l.poller.test_finish_round();
        let event =
            l.rx.try_iter()
                .find(|event| matches!(event, Event::PollChanged(path) if path == &root));
        assert!(
            event.is_some(),
            "first publication must retain the same-root poll baseline"
        );
        assert!(l.feed(event.unwrap()) == Control::Continue);
        l.said()
    };
    if observed {
        assert!(poll(&mut l).contains(r#""t":"changed""#));
    }
    let first = land(&mut l, first);
    assert!(first.contains(r#""t":"searched","n":1"#), "{first}");
    if !observed {
        assert!(poll(&mut l).is_empty());
    }
    assert!(
        l.st.contents.busy(),
        "the first scan owes a follow-up for the server create"
    );
    let second = completion(&l, &root, &["hit.txt", "server.txt"], 7);
    let correction = land(&mut l, second);
    assert!(
        correction.contains(r#""t":"searched","n":2"#) && correction.contains(r#""gen":7"#),
        "{correction}"
    );
    assert!(!l.st.contents.busy());
}

#[test]
fn contents_first_poll_observed_during_scan_is_replayed() {
    poll_before_or_after_publication(true);
}

#[test]
fn contents_first_poll_observed_after_publication_is_replayed() {
    poll_before_or_after_publication(false);
}

fn setup_permissions(l: &mut Loop, nested: bool) -> (PathBuf, PathBuf, &'static str, i32) {
    let root = l.dir.dir("scope");
    let name = if nested {
        l.dir.dir("scope/sub");
        "sub/hit.txt"
    } else {
        "hit.txt"
    };
    let hit = l.dir.file(&format!("scope/{name}"), "needle\n");
    fs::set_permissions(&hit, fs::Permissions::from_mode(0o644)).unwrap();
    query(l, &root, 7);
    let first = completion(l, &root, &[name], 7);
    let wd = first.armed.as_ref().unwrap().0;
    assert!(land(l, first).contains(r#""p":33188"#));
    (root, hit, name, wd)
}

fn request_permissions(l: &mut Loop, paths: &[&Path], mode: &str) -> String {
    let paths: Vec<_> = paths.iter().map(|path| text(path)).collect();
    let modes = vec![mode; paths.len()];
    assert!(
        l.request(&format!(
            r#"{{"c":"permissionsBatch","id":7,"paths":{paths:?},"modes":{modes:?}}}"#
        )) == Control::Continue
    );
    l.said()
}

fn verify_permission_refresh(l: &mut Loop, root: &Path, names: &[&str], mode: Option<u32>) {
    assert!(
        l.st.contents.busy(),
        "the completed permissions change owes a contents refresh"
    );
    let result = completion(l, root, names, 7);
    let reply = land(l, result);
    assert_eq!(reply.matches(r#""t":"searched""#).count(), 1, "{reply}");
    assert!(reply.contains(r#""gen":7"#), "{reply}");
    assert!(
        reply.contains(&format!(r#""t":"searched","n":{}"#, names.len())),
        "{reply}"
    );
    if let Some(mode) = mode {
        assert!(reply.contains(&format!(r#""p":{mode}"#)), "{reply}");
    }
    assert!(!l.st.contents.busy());
}

#[test]
fn contents_permissions_batch_refreshes_nested_metadata() {
    let mut l = Loop::new("contents-permissions-metadata");
    let (root, hit, name, _) = setup_permissions(&mut l, true);
    assert!(request_permissions(&mut l, &[&hit], "600").contains(r#""ok":true"#));
    verify_permission_refresh(&mut l, &root, &[name], Some(0o100600));
}

#[test]
fn contents_permissions_batch_direct_child_refreshes_once() {
    let mut l = Loop::new("contents-permissions-direct");
    let (root, hit, name, wd) = setup_permissions(&mut l, false);
    assert!(request_permissions(&mut l, &[&hit], "600").contains(r#""ok":true"#));
    assert!(
        !l.st.contents.busy(),
        "the root watch owns the direct write"
    );
    change(&mut l, wd);
    verify_permission_refresh(&mut l, &root, &[name], Some(0o100600));
}

#[test]
fn contents_partial_inline_permissions_uses_only_applied_steps() {
    let mut l = Loop::new("contents-permissions-partial");
    let (root, hit, name, _) = setup_permissions(&mut l, true);
    let other = l.dir.file("scope/sub/other.txt", "other\n");
    permissions::test_fail_at(Some(1));
    permissions::test_fail_restore(true);
    let reply = request_permissions(&mut l, &[&hit, &other], "600");
    permissions::test_fail_at(None);
    permissions::test_fail_restore(false);

    assert!(reply.contains("1 of 2 items were changed"), "{reply}");
    verify_permission_refresh(&mut l, &root, &[name], Some(0o100600));
}

#[test]
fn contents_partial_remote_permissions_uses_applied_steps_on_worker_completion() {
    let mut l = Loop::new("contents-permissions-worker");
    let (root, hit, name, _) = setup_permissions(&mut l, true);
    let remote = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    permissions::work::apply_batch_with(
        &mut l.out,
        &mut l.ops,
        vec![text(&hit)],
        vec!["600".into()],
        7,
        EVENT_DEADLINE,
        |items| {
            Err(BatchError {
                msg: "rollback failed".into(),
                applied: permissions::apply_many(&items).unwrap(),
            })
        },
    );
    let done = l._ops.recv_timeout(EVENT_DEADLINE).unwrap();
    assert!(matches!(
        done,
        OpMsg::PermissionsBatchDone { result: Err(_), .. }
    ));

    // Keep the real worker completion and let the correction publish through the local test fixture.
    drop(remote);
    assert!(l.feed(Event::Op(done)) == Control::Continue);
    assert!(l.said().contains("rollback failed"));
    verify_permission_refresh(&mut l, &root, &[name], Some(0o100600));
}

#[test]
fn contents_refresh_remaps_uncached_marks_and_the_cursor_by_path() {
    let mut l = Loop::new("contents-remap");
    let root = l.dir.dir("scope");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        l.dir.file(&format!("scope/{name}"), "needle\n");
    }
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["a.txt", "b.txt", "c.txt", "d.txt"], 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);
    let from = l.st.generation;

    fs::remove_file(root.join("a.txt")).unwrap();
    change(&mut l, wd);
    let second = completion(&l, &root, &["b.txt", "c.txt", "d.txt"], 7);
    land(&mut l, second);
    fs::remove_file(root.join("b.txt")).unwrap();
    change(&mut l, wd);
    let third = completion(&l, &root, &["c.txt", "d.txt"], 7);
    land(&mut l, third);

    assert!(
        l.request(&format!(
            r#"{{"c":"searchremap","gen":7,"from":{from},"rows":[0,2,3],"cursor":3}}"#
        )) == Control::Continue
    );
    let reply = l.said();
    assert!(crate::json::field_bool(&reply, "ok"), "{reply}");
    assert_eq!(
        crate::json::field_usize_array(&reply, "rows"),
        [0, 1],
        "{reply}"
    );
    assert_eq!(
        crate::json::field_usize(&reply, "cursor"),
        Some(1),
        "{reply}"
    );
    assert_eq!(
        crate::json::field_usize(&reply, "listing"),
        Some(l.st.generation as usize),
        "{reply}"
    );
}

#[test]
fn contents_refresh_batches_current_mark_identities_without_changing_the_window() {
    let mut l = Loop::new("contents-remap-marks");
    let root = l.dir.dir("scope");
    let names: Vec<_> = (0..257).map(|i| format!("file{i:03}.txt")).collect();
    for name in &names {
        l.dir.file(&format!("scope/{name}"), "needle before\n");
    }
    let hits: Vec<_> = names.iter().map(String::as_str).collect();
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &hits, 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);
    let from = l.st.generation;
    fs::write(root.join(&names[0]), "needle updated\n").unwrap();
    change(&mut l, wd);
    let second = completion(&l, &root, &hits, 7);
    land(&mut l, second);
    l.st.contents.held.as_mut().unwrap().matches[256].operable = false;
    let window = l.st.contents.window;
    let rows: Vec<_> = (0..257).collect();
    assert!(l.request(&format!(
        r#"{{"c":"searchremap","gen":7,"from":{from},"rows":{rows:?},"cursor":256,"markIdentity":true}}"#,
    )) == Control::Continue);
    let reply = l.said();
    let batches: Vec<_> = reply.lines().map(|line| crate::jsondoc::parse(line).unwrap()).collect();
    assert_eq!(batches.len(), 2);
    for (i, batch) in batches.iter().enumerate() {
        let flag = |key| batch.get(key).and_then(crate::jsondoc::Json::as_bool);
        let count = |key| batch.get(key).and_then(crate::jsondoc::Json::as_f64).map(|n| n as u64);
        assert_eq!(flag("ok"), Some(true));
        assert_eq!(flag("more"), Some(i == 0));
        assert_eq!(count("gen"), Some(7));
        assert_eq!(count("from"), Some(from));
        assert_eq!(count("listing"), Some(l.st.generation));
        let marks = batch.get("marks").unwrap().as_array().unwrap();
        assert_eq!(marks.len(), if i == 0 { 256 } else { 1 });
        for (at, mark) in marks.iter().enumerate() {
            let index = i * 256 + at;
            assert_eq!(mark.get("row").and_then(crate::jsondoc::Json::as_f64), Some(index as f64));
            assert_eq!(mark.get("path").and_then(crate::jsondoc::Json::as_str), Some(hits[index]));
            assert_eq!(mark.get("operable").and_then(crate::jsondoc::Json::as_bool), Some(index != 256));
            assert_eq!(mark.get("directory").and_then(crate::jsondoc::Json::as_bool), Some(false));
        }
    }
    assert_eq!(l.st.contents.window, window);
}

fn permission_reply(l: &mut Loop, request: &str, worker: bool) -> String {
    assert!(l.request(request) == Control::Continue);
    if worker {
        let done = l._ops.recv_timeout(EVENT_DEADLINE).unwrap();
        assert!(l.feed(Event::Op(done)) == Control::Continue);
    }
    l.said()
}

fn single_permission_refresh(worker: bool, nested: bool, mode: &str) {
    let mut l = Loop::new("contents-single-permission");
    let (root, hit, name, wd) = setup_permissions(&mut l, nested);
    let remote = worker.then(|| crate::backend::iomount::test_hold_body(remote_body(l.dir.path())));
    let inspect = format!(
        r#"{{"c":"permissions","op":"inspect","id":7,"path":"{}"}}"#,
        crate::json::escape(&text(&hit))
    );
    let reply = permission_reply(&mut l, &inspect, worker);
    assert!(reply.contains(r#""op":"inspect","ok":true"#), "{reply}");
    let apply = format!(r#"{{"c":"permissions","op":"apply","id":7,"mode":"{mode}"}}"#);
    assert!(l.request(&apply) == Control::Continue);
    if worker {
        let done = l._ops.recv_timeout(EVENT_DEADLINE).unwrap();
        assert!(matches!(
            done,
            OpMsg::PermissionsApplied { result: Ok(_), .. }
        ));
        drop(remote);
        assert!(l.feed(Event::Op(done)) == Control::Continue);
    }
    let reply = l.said();
    assert!(reply.contains(r#""op":"apply","ok":true"#), "{reply}");
    let bits = u32::from_str_radix(mode, 8).unwrap();
    assert_eq!(hit.metadata().unwrap().mode() & 0o777, bits);
    if !nested {
        assert!(
            !l.st.contents.busy(),
            "the root watch owns the direct write"
        );
        change(&mut l, wd);
    }
    if bits == 0 {
        verify_permission_refresh(&mut l, &root, &[], None);
    } else {
        verify_permission_refresh(&mut l, &root, &[name], Some(0o100000 | bits));
    }
}

#[test]
fn contents_single_permissions_refreshes_nested_membership() {
    single_permission_refresh(false, true, "000");
}

#[test]
fn contents_single_permissions_refreshes_nested_metadata() {
    single_permission_refresh(false, true, "600");
}

#[test]
fn contents_single_permissions_worker_refreshes_nested_metadata() {
    single_permission_refresh(true, true, "600");
}

#[test]
fn contents_single_permissions_direct_child_refreshes_once() {
    single_permission_refresh(false, false, "600");
}

#[test]
fn contents_mode_undo_restores_nested_hit() {
    let mut l = Loop::new("contents-mode-undo");
    let (root, hit, name, _) = setup_permissions(&mut l, true);
    assert!(request_permissions(&mut l, &[&hit], "000").contains(r#""ok":true"#));
    verify_permission_refresh(&mut l, &root, &[], None);

    let reply = permission_reply(&mut l, r#"{"c":"undo"}"#, true);
    assert!(
        reply.contains(r#""t":"undone","op":"permissions","ok":true"#),
        "{reply}"
    );
    verify_permission_refresh(&mut l, &root, &[name], Some(0o100644));

    let reply = permission_reply(&mut l, r#"{"c":"redo"}"#, true);
    assert!(
        reply.contains(r#""t":"redone","op":"permissions","ok":true"#),
        "{reply}"
    );
    verify_permission_refresh(&mut l, &root, &[], None);
}
