use super::*;

#[test]
fn window_mountinfo_failure_preserves_the_path_and_cause() {
    let dir = super::super::testdir::TestDir::new("window-mount-table");
    let (events, _rx) = super::super::events::channel();
    let mut state = State::new(super::super::dirsizeworker::Worker::new(events));
    state.base = dir.path().to_path_buf();
    let error = super::super::iomount::with_mountinfo_failure(|| {
        match window_metas(&mut state, 0, 1) {
            Ok(_) => panic!("window_metas must report the mount table read failure"),
            Err(error) => error,
        }
    });
    let reply = error_line(&error);
    assert_eq!(
        crate::json::field_str(&reply, "where").as_deref(),
        Some("window")
    );
    assert_eq!(
        crate::json::field_str(&reply, "path").as_deref(),
        dir.path().to_str()
    );
    assert_eq!(
        crate::json::field_str(&reply, "msg").as_deref(),
        Some("/proc/self/mountinfo: fixture mount table read failed")
    );
}

#[test]
fn cached_gvfs_search_window_answers_inline_on_stuck_mount() {
    struct ClearStuck(std::path::PathBuf);
    impl Drop for ClearStuck {
        fn drop(&mut self) {
            super::super::iomount::clear_stuck(&self.0);
        }
    }
    let dir = super::super::testdir::TestDir::new("window-cached-gvfs");
    let bridge = dir.dir("bridge");
    let share = dir.dir("bridge/smb-share:server=nas,share=lab");
    super::super::gvfsroot::with_test_bridge(bridge.to_str().unwrap(), || {
        let mount = super::super::extclass::gvfs_root(&share).unwrap();
        super::super::iomount::mark_stuck(&mount);
        let _clear = ClearStuck(mount);
        let (events, _rx) = super::super::events::channel();
        let mut state = State::new(super::super::dirsizeworker::Worker::new(events));
        state.base = share.clone();
        state.listing.search_links = true;
        state.listing.base_dev = 77;
        let rows = vec![
            ("doc.txt".to_string(), false, false),
            ("shortcut".to_string(), false, false),
        ];
        let gio_rows = vec![
            (
                0,
                super::super::searchread::GioStat {
                    mode: 0o100644,
                    size: 1234,
                    mtime: 9999,
                },
                false,
                String::new(),
            ),
            (
                1,
                super::super::searchread::GioStat {
                    mode: 0o120777,
                    size: 4,
                    mtime: 8888,
                },
                true,
                "doc.txt".to_string(),
            ),
        ];
        state.listing.push_search_rows(&rows, &gio_rows);
        assert!(matches!(read(&mut state, 0, 2).unwrap(), Read::Here(..)));
        let (metas, _) = window_metas(&mut state, 0, 2).expect("cached search window must bypass stuck mount");
        assert_eq!(metas.len(), 2);
        assert_eq!((metas[0].size, metas[0].mtime, metas[0].mode, metas[0].dev), (1234, 9999, 0o100644, 77));
        assert_eq!((metas[1].size, metas[1].mtime, metas[1].target.as_str()), (4, 8888, "doc.txt"));

        // Uncached rows still route through the remote mount worker.
        let uncached = vec![("uncached.txt".to_string(), false, false)];
        state.listing.push_search_rows(&uncached, &[]);
        assert!(matches!(read(&mut state, 2, 1).unwrap(), Read::Away(..)));
        assert!(window_metas(&mut state, 2, 1).is_err());
    });
}
