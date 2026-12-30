use super::*;
use crate::backend::{searchjobs, searchwalk::WalkProbes};
use crate::json::{escape, field_bool};
use std::os::unix::fs::PermissionsExt;

#[test]
fn inline_permissions_batch_refreshes_an_unwatched_descendant() {
    check_permissions(false, true, false);
}

#[test]
fn inline_permissions_apply_refreshes_an_unwatched_descendant() {
    check_permissions(true, true, false);
}

#[test]
fn inline_permissions_watched_descendant_uses_only_its_watch_delta() {
    for single in [false, true] {
        check_permissions(single, false, false);
    }
}

#[test]
fn inline_permissions_mixed_batch_owes_only_unwatched_metadata() {
    check_permissions(false, true, true);
}

fn check_permissions(single: bool, unwatched: bool, mixed: bool) {
    let d = TestDir::new("inline-permissions");
    d.dir("docs");
    let hit = d.isolated_file("docs/hit.txt", "");
    let local = mixed.then(|| d.isolated_file("hit.txt", ""));
    std::fs::set_permissions(&hit, std::fs::Permissions::from_mode(0o644)).unwrap();
    let probes = Arc::new(WalkProbes::new());
    let mut body = "1 0 8:1 / / rw - ext4 /dev/a rw\n".to_string();
    if unwatched {
        body.push_str(&format!(
            "30 1 0:45 / {} rw - nfs server:/share rw\n",
            d.join("docs").display()
        ));
    }
    *probes.body.lock().unwrap() = Some(body);
    let mut wire = Wire::with_probes(&d, probes);
    wire.release.send(()).unwrap();
    let walked = wire.next_walked();
    wire.event(walked);
    let session = wire.st.search_session.as_ref().unwrap();
    let watch = &session.watch.as_ref().unwrap().core;
    assert!(watch.covers_directory(Path::new("")));
    assert_eq!(watch.covers_directory(Path::new("docs")), !unwatched);
    assert!(wire.delta_queue_is_empty());
    let initial = wire.ask(r#"{"c":"searchquery","query":"hit","gen":7,"count":10,"sizes":0}"#);
    check_mode(&initial, 0o644);

    let path = escape(hit.to_str().unwrap());
    let changed = if single {
        let inspected = wire.ask(&format!(
            r#"{{"c":"permissions","op":"inspect","path":"{path}","id":9}}"#
        ));
        assert!(inspected.iter().any(|line| field_bool(line, "ok")), "{inspected:?}");
        wire.ask(r#"{"c":"permissions","op":"apply","mode":"600","id":9}"#)
    } else {
        let (paths, modes) = match local {
            Some(local) => (
                format!(r#""{path}","{}""#, escape(local.to_str().unwrap())),
                r#""600","600""#,
            ),
            None => (format!(r#""{path}""#), r#""600""#),
        };
        wire.ask(&format!(
            r#"{{"c":"permissionsBatch","paths":[{paths}],"modes":[{modes}],"id":9}}"#
        ))
    };
    assert_eq!(std::fs::metadata(hit).unwrap().permissions().mode() & 0o777, 0o600, "{changed:?}");
    wire.pending.extend(wire.receiver.try_iter());
    let refresh = wire.pending.iter().position(|event| matches!(event, Event::SearchRefresh));
    let session = wire.st.search_session.as_ref().unwrap();
    if unwatched {
        let debt = session.pending_delta.as_ref().expect("unwatched metadata is owed");
        assert_eq!(debt.touches.touched, [PathBuf::from("docs/hit.txt")].into());
        assert!(!debt.touches.touched_all);
        let refresh = wire.pending.remove(refresh.expect("inline permission write queues SearchRefresh")).unwrap();
        let mut jobs = searchjobs::Gate::default();
        assert!(wire.event_with_jobs(refresh, Some(&mut jobs)).is_empty());
        check_mode(&wire.finish_search_job(&mut jobs), 0o600);
        assert!(!jobs.busy());
        if !mixed {
            assert!(wire.delta_queue_is_empty());
        }
    } else {
        assert!(session.pending_delta.is_none());
        assert!(refresh.is_none(), "watched permissions rely on inotify");
        let delta = wire.next(|event| matches!(event, Event::SearchDelta(_)));
        let Event::SearchDelta(token) = delta else { unreachable!() };
        check_mode(&wire.event(delta), 0o600);
        assert!(wire.event(Event::SearchDelta(token)).is_empty());
        assert!(wire.delta_queue_is_empty());
    }
    assert!(!wire.pending.iter().any(|event| matches!(event, Event::SearchRefresh)));
    wire.st.search_session.take().unwrap().close();
}

fn check_mode(lines: &[String], mode: u32) {
    let windows: Vec<_> = lines.iter().filter(|line| field_str(line, "t").as_deref() == Some("rows")).collect();
    assert_eq!(windows.len(), 1, "expected one search window: {lines:?}");
    assert_eq!(field_usize(windows[0], "gen"), Some(7));
    let Ok(flea::protocol::Reply::Rows { rows, .. }) = flea::protocol::parse_reply(windows[0]) else {
        panic!("expected rows: {windows:?}");
    };
    let hit = rows.iter().find(|row| row.name == "docs/hit.txt").unwrap();
    assert_eq!(hit.mode & 0o777, mode);
}
