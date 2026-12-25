// Path-addressed menu requests use the production loop and keep the active listing intact.
use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::MetadataExt;

#[test]
fn ey379_wire_path_snapshot_tags_and_replacement_never_alias_the_active_row() {
    let _tags = super::super::tags::SEAM
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let d = TestDir::new("menu-neighbour-wire");
    let active = d.dir("active");
    let active_file = d.file("active/active.txt", "active");
    let neighbour = d.file("other.txt", "neighbour");
    let tb = Tables::load();
    let (events, _) = crate::backend::events::channel();
    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    st.base = active.clone();
    st.listing.push("active.txt", false);
    let (results, _) = channel();
    let cache_root = d.join("cache");
    let pool = Pool::new(
        1,
        results,
        cache_root.clone(),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let cache = Cache::at(cache_root);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = super::super::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let path = crate::json::escape(&neighbour.to_string_lossy());
    let mut out = Vec::new();
    let mut request = |line: &str, st: &mut State, ops: &mut Ops, out: &mut Vec<u8>| {
        assert!(
            handle_line(
                line,
                out,
                st,
                RequestContext { tb: &tb, pool: &pool, cache: &cache, ops, flash: &mut flash, watch: &mut watch, peeks: &mut peeks, fsinfo: &mut fsinfo, poller: &poller, loop_tx: &events, gate: &mut gate }
            ) == Control::Continue
        );
    };
    request(
        &format!(
            r#"{{"c":"menuaction","op":"snapshot","id":7,"paths":["{path}"],"cursorPath":"{path}"}}"#
        ),
        &mut st,
        &mut ops,
        &mut out,
    );
    let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("menu snapshot reply")
    };
    assert!(line.contains(r#""ok":true"#), "{line}");
    assert_eq!(crate::json::field_usize_array(&line, "kinds"), [0o100000]);
    assert_eq!(crate::json::field_usize_array(&line, "modes").len(), 1);
    request(
        r#"{"c":"menuaction","op":"validate","id":7,"action":"copyAs:copyPath"}"#,
        &mut st,
        &mut ops,
        &mut out,
    );
    let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("menu validation reply")
    };
    assert_eq!(
        crate::json::field_str_array(&line, "paths"),
        [neighbour.to_string_lossy().as_ref()]
    );
    request(
        r#"{"c":"menuaction","op":"settags","id":7,"change":"add","tag":"Red"}"#,
        &mut st,
        &mut ops,
        &mut out,
    );
    assert_eq!(super::super::tags::read(&neighbour).unwrap(), ["Red"]);
    assert!(super::super::tags::read(&active_file).unwrap().is_empty());
    assert_eq!(ops.journal.len(), 1);
    request(
        r#"{"c":"menuaction","op":"tagstates","id":7,"tagId":9}"#,
        &mut st,
        &mut ops,
        &mut out,
    );
    let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
        panic!("tag states reply")
    };
    assert_eq!(crate::json::field_usize(&line, "id"), Some(9));
    assert_eq!(crate::json::field_str_array(&line, "applied"), ["Red"]);

    std::fs::rename(&neighbour, d.join("old.txt")).unwrap();
    d.file("other.txt", "replacement");
    out.clear();
    request(
        r#"{"c":"menuaction","op":"settags","id":7,"change":"add","tag":"Blue"}"#,
        &mut st,
        &mut ops,
        &mut out,
    );
    assert!(String::from_utf8_lossy(&out).contains("Selected item changed"));
    assert!(super::super::tags::read(&neighbour).unwrap().is_empty());
    assert!(super::super::tags::read(&active_file).unwrap().is_empty());
    assert_eq!(st.base, active);
    assert_eq!(st.listing.name(0), "active.txt");
    assert_eq!(st.listing.len(), 1);
}

#[test]
fn gvfs_wire_snapshot_reuses_listing_metadata_without_lstat() {
    let d = TestDir::new("menu-gvfs-wire");
    let share = d.dir("smb-share:server=nas,share=lab/dir");
    let bridge = d.path().to_str().unwrap();
    let tb = Tables::load();
    let (events, _) = crate::backend::events::channel();
    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    let share_meta = share.metadata().unwrap();
    st.base = share.clone();
    st.listing.base_dev = share_meta.dev();
    st.listing.base_ino = Some(share_meta.ino());
    for name in ["ghost_a.txt", "ghost_b.txt"] {
        let row = st.listing.push_entry(name, false, false).unwrap();
        st.listing.gio_meta.push(crate::backend::listing::GioMeta {
            name_off: st.listing.spans[row].off,
            mode: 0o100700,
            size: 10,
            mtime: 1_700_000_000,
        });
    }
    let (results, _) = channel();
    let cache_root = d.join("cache");
    let pool = Pool::new(
        1,
        results,
        cache_root.clone(),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let cache = Cache::at(cache_root);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = super::super::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let mut out = Vec::new();
    let p0 = crate::json::escape(&share.join("ghost_a.txt").to_string_lossy());
    let p1 = crate::json::escape(&share.join("ghost_b.txt").to_string_lossy());
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        for req in [
            r#"{"c":"menuaction","op":"snapshot","id":11,"rows":[0,1],"cursor":0}"#.to_string(),
            format!(
                r#"{{"c":"menuaction","op":"snapshot","id":12,"paths":["{p0}","{p1}"],"cursorPath":"{p0}"}}"#
            ),
        ] {
            assert!(
                handle_line(
                    &req,
                    &mut out,
                    &mut st,
                    RequestContext {
                        tb: &tb,
                        pool: &pool,
                        cache: &cache,
                        ops: &mut ops,
                        flash: &mut flash,
                        watch: &mut watch,
                        peeks: &mut peeks,
                        fsinfo: &mut fsinfo,
                        poller: &poller,
                        loop_tx: &events,
                        gate: &mut gate,
                    }
                ) == Control::Continue
            );
            let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
                panic!("menu snapshot reply");
            };
            assert!(line.contains(r#""ok":true"#), "expected zero-lstat GVFS snapshot: {line}");
            assert_eq!(
                crate::json::field_usize_array(&line, "kinds"),
                [0o100000, 0o100000]
            );
            assert_eq!(
                crate::json::field_usize_array(&line, "modes"),
                [0o100700, 0o100700]
            );
        }
    });
}

#[test]
fn gvfs_parent_redirect_to_other_device_refuses_menu_rename() {
    let d = TestDir::new("menu-gvfs-redirect");
    let share = d.dir("smb-share:server=nas,share=lab/dir");
    let remote = d.file("smb-share:server=nas,share=lab/dir/real.txt", "remote");
    let local_dir = d.dir("local");
    let local_file = d.file("local/real.txt", "local-secret");
    let local_dev = local_file.symlink_metadata().unwrap().dev();
    let share_dev = if local_dev == u64::MAX { 1 } else { local_dev + 1 };
    let bridge = d.path().to_str().unwrap();
    let tb = Tables::load();
    let (events, _) = crate::backend::events::channel();
    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    st.base = share.clone();
    st.listing.base_dev = share_dev;
    st.listing.base_ino = Some(1);
    let row = st.listing.push_entry("real.txt", false, false).unwrap();
    st.listing.gio_meta.push(crate::backend::listing::GioMeta {
        name_off: st.listing.spans[row].off,
        mode: 0o100700,
        size: 6,
        mtime: 1_700_000_000,
    });
    let (results, _) = channel();
    let cache_root = d.join("cache");
    let pool = Pool::new(
        1,
        results,
        cache_root.clone(),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let cache = Cache::at(cache_root);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = super::super::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let mut out = Vec::new();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        assert!(
            handle_line(
                r#"{"c":"menuaction","op":"snapshot","id":21,"rows":[0],"cursor":0}"#,
                &mut out,
                &mut st,
                RequestContext { tb: &tb, pool: &pool, cache: &cache, ops: &mut ops, flash: &mut flash, watch: &mut watch, peeks: &mut peeks, fsinfo: &mut fsinfo, poller: &poller, loop_tx: &events, gate: &mut gate },
            ) == Control::Continue
        );
        let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("menu snapshot reply");
        };
        assert!(line.contains(r#""ok":true"#), "expected snapshot ok: {line}");

        // Redirect the share folder to a local folder on another device while the menu is open.
        std::fs::remove_file(&remote).unwrap();
        std::fs::remove_dir(&share).unwrap();
        std::os::unix::fs::symlink(&local_dir, &share).unwrap();

        let target = share.join("real.txt").to_string_lossy().into_owned();
        out.clear();
        super::super::renamework::test_request(&mut out, &mut ops, |out, ops| {
            super::super::opsdispatch::do_menu_rename(out, ops, &target, "stolen.txt", 21)
        });
        let rename_reply = String::from_utf8_lossy(&out);
        assert!(
            rename_reply.contains("Selected item changed; reopen the menu."),
            "redirected parent must refuse menu rename: {rename_reply}"
        );
        assert!(
            !rename_reply.contains(r#""ok":true"#),
            "redirected parent must not succeed: {rename_reply}"
        );
        assert_eq!(std::fs::read_to_string(&local_file).unwrap(), "local-secret");
        assert!(!local_dir.join("stolen.txt").exists());

        assert!(
            handle_line(
                r#"{"c":"menuaction","op":"validate","id":21,"action":"rename"}"#,
                &mut out,
                &mut st,
                RequestContext { tb: &tb, pool: &pool, cache: &cache, ops: &mut ops, flash: &mut flash, watch: &mut watch, peeks: &mut peeks, fsinfo: &mut fsinfo, poller: &poller, loop_tx: &events, gate: &mut gate },
            ) == Control::Continue
        );
        let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("menu validate reply");
        };
        assert!(
            line.contains("Selected item changed; reopen the menu."),
            "redirected parent must refuse validate: {line}"
        );
    });
}

#[test]
fn gvfs_listing_without_captured_device_falls_back_to_lstat() {
    let d = TestDir::new("menu-gvfs-nodev");
    let share = d.dir("smb-share:server=nas,share=lab/dir");
    let bridge = d.path().to_str().unwrap();
    let tb = Tables::load();
    let (events, _) = crate::backend::events::channel();
    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    st.base = share.clone();
    let row = st.listing.push_entry("ghost.txt", false, false).unwrap();
    st.listing.gio_meta.push(crate::backend::listing::GioMeta {
        name_off: st.listing.spans[row].off,
        mode: 0o100700,
        size: 10,
        mtime: 1_700_000_000,
    });
    let (results, _) = channel();
    let cache_root = d.join("cache");
    let pool = Pool::new(
        1,
        results,
        cache_root.clone(),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let cache = Cache::at(cache_root);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = super::super::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let mut out = Vec::new();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        assert!(
            handle_line(
                r#"{"c":"menuaction","op":"snapshot","id":22,"rows":[0],"cursor":0}"#,
                &mut out,
                &mut st,
                RequestContext { tb: &tb, pool: &pool, cache: &cache, ops: &mut ops, flash: &mut flash, watch: &mut watch, peeks: &mut peeks, fsinfo: &mut fsinfo, poller: &poller, loop_tx: &events, gate: &mut gate },
            ) == Control::Continue
        );
        let OpMsg::Meta { line } = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!("menu snapshot reply");
        };
        assert!(
            line.contains(r#""ok":false"#) && line.contains("Could not inspect selected item"),
            "missing captured device must fall back to lstat: {line}"
        );
    });
}
