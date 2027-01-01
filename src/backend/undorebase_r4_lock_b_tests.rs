// Additional lock-freedom and redo-only slice capture tests split from undorebase_r4_lock_tests.rs.
use super::*;

// DiskLinks skips remote/FUSE mounts so a hung network mount can never block journal finish.
#[test]
fn r4_disk_links_skips_remote_fuse_mounts() {
    let root = TestDir::new("undorebase-r4-remote-skip");
    let remote_root = root.dir("remote_mount");
    let sub = root.dir("remote_mount/real");
    let remote_alias = remote_root.join("alias");
    symlink(&sub, &remote_alias).unwrap();

    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n2 1 0:99 / {} rw - fuse.sshfs host:/share rw\n",
        remote_root.display()
    );
    let _guard = iomount::test_hold_body(body);

    undoprobe::reset();
    let mut disk = DiskLinks::default();
    disk.probe_dirs(vec![
        remote_alias.clone(),
        PathBuf::from("/run/user/1000/gvfs/sftp:host=example/dir"),
    ]);
    let counts = undoprobe::snapshot();
    assert!(
        !disk.has_links(),
        "remote symlink must not be probed or cached"
    );
    assert_eq!(counts.locked_read_links, 0);
}

// Large undo stack (1,000 steps) + 1 pending redo must parse ONLY the redo slice during capture, skipping undo completely.
#[test]
fn r5_large_undo_with_one_pending_redo_skips_undo_during_capture() {
    for fallback in [false, true] {
        let root = TestDir::new("undorebase-r5-redo-only-cap");
        let runtime = root.join("runtime");
        let shared = Shared::at(runtime.clone()).unwrap();
        let undo: Vec<Entry> = (0..5u64)
            .map(|salt| Entry {
                op: format!("move {salt}"),
                steps: (0..200u64)
                    .map(|n| Step::Moved {
                        from: PathBuf::from(format!(
                            "/journal/project-{salt}/assets/file-{n:05}.png"
                        )),
                        to: PathBuf::from(format!(
                            "/journal/archive-{salt}/assets/file-{n:05}.png"
                        )),
                        before: reg(salt * 10_000 + n),
                        after: reg(salt * 10_000 + 5_000 + n),
                        rename_fat: false,
                    })
                    .collect(),
            })
            .collect();
        let target_old = reg(10_000 + 5_000);
        let target_new = reg(999_001);
        let pending = Replay::from_steps(
            "copy".into(),
            vec![(
                Step::Copied {
                    from: PathBuf::from("/journal/new-0"),
                    to: PathBuf::from("/journal/copy-0"),
                    source: target_old.clone(),
                    created: reg(999_002),
                    manifest: None,
                    manifest_nonce: None,
                    merge: false,
                    rename_fat: false,
                },
                Some(target_old.clone()),
                None,
                None,
            )],
        );
        let doc = Doc {
            undo,
            redo: vec![StoredRedo::Ok(pending)],
            push_gen: 3,
            job_gen: 3,
        };
        let mut text = render(&encode(&doc));
        if fallback {
            text = format!(" {}", text.trim_start());
        }
        let size = text.len() as u64;
        std::fs::write(runtime.join(JOURNAL_FILE), &text).unwrap();

        let entry = Entry {
            op: "mkdir".into(),
            steps: vec![Step::MadeDir {
                path: PathBuf::from("/journal/new-0"),
                identity: target_new.clone(),
            }],
        };
        let recreated = vec![(
            CompactPath::from_path(std::path::Path::new("/journal/new-0")),
            target_old,
            target_new,
        )];
        undoprobe::reset();
        finish_redone(&shared, entry, &[], &recreated, &[], false).unwrap();
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.capture_reads, 1,
            "fallback={fallback}: capture read counted"
        );
        assert_eq!(
            counts.capture_bytes_read, size,
            "fallback={fallback}: capture bytes read counted"
        );
        assert_eq!(
            counts.capture_decodes, 1,
            "fallback={fallback}: redo-only capture parsed once"
        );
        assert!(
            counts.capture_bytes_parsed > 0 && counts.capture_bytes_parsed * 10 < size,
            "fallback={fallback}: capture parsed {} bytes vs {} total journal (must skip undo)",
            counts.capture_bytes_parsed,
            size
        );
        assert_eq!(
            counts.decodes,
            if fallback { 2 } else { 1 },
            "fallback={fallback}: commit decode count"
        );
        if !fallback {
            assert_eq!(
                counts.parsed, 1,
                "canonical commit parses only the 1 pending redo step, 0 undo steps"
            );
        }
    }
}
