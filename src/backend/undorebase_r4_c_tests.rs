// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Renamed parent symlink (both absolute and relative) follows recreated target dir.
#[test]
fn r4_renamed_parent_symlink_follows_recreated_target_abs_and_rel() {
    for mode in MODES {
        for relative in [false, true] {
            let root = TestDir::new("undorebase-r4-moved-alias");
            let history = root.join("history");
            let source = root.file("source", "mine");
            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }

            let (real_dir, mkdir_steps) =
                crate::backend::newfolder::mkdir(root.path(), "").unwrap();
            let dir_t0 = ItemIdentity::inspect(&real_dir).unwrap();
            journal.push(Entry {
                op: "mkdir".into(),
                steps: mkdir_steps,
            });
            wait_next_ctime_tick(root.path(), &dir_t0);
            let alias = root.join("alias");
            let new_alias = root.join("new_alias");
            if relative {
                symlink(real_dir.file_name().unwrap(), &alias).unwrap();
            } else {
                symlink(&real_dir, &alias).unwrap();
            }

            let before = ItemIdentity::inspect(&alias).unwrap();
            std::fs::rename(&alias, &new_alias).unwrap();
            let after = ItemIdentity::inspect(&new_alias).unwrap();
            journal.push(Entry {
                op: "rename".into(),
                steps: vec![Step::Moved {
                    from: alias.clone(),
                    to: new_alias.clone(),
                    before,
                    after,
                    rename_fat: false,
                }],
            });

            let link_path = new_alias.join("one");
            let (lid, _) = link::place(&LinkKind::Hard, &source, &link_path, None).unwrap();
            journal.push(Entry {
                op: "link".into(),
                steps: vec![Step::Linked {
                    path: link_path.clone(),
                    identity: lid,
                    source,
                    kind: LinkKind::Hard,
                }],
            });

            journal.undo().unwrap();
            journal.undo().unwrap();
            journal.undo().unwrap();
            let _bump = root.dir("bump_dir");

            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "mkdir",
                "{mode:?} rel={relative}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "rename",
                "{mode:?} rel={relative}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "link",
                "{mode:?} rel={relative}"
            );
            assert_eq!(std::fs::read_to_string(&link_path).unwrap(), "mine");
        }
    }
}

// Pending symlink creation resolves in execution order, and pending
// trash + retarget prevents stale disk symlink from matching old recreated directory.
#[test]
fn r4_pending_symlink_create_and_retarget_follow_virtual_overlay() {
    for mode in MODES {
        for kind in [LinkKind::Absolute, LinkKind::Relative] {
            let root = TestDir::new("undorebase-r4-pending-sym");
            let history = root.join("history");
            let source = root.file("source", "mine");
            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }

            let (real_dir, mkdir_steps) =
                crate::backend::newfolder::mkdir(root.path(), "").unwrap();
            let dir_t0 = ItemIdentity::inspect(&real_dir).unwrap();
            journal.push(Entry {
                op: "mkdir".into(),
                steps: mkdir_steps,
            });
            wait_next_ctime_tick(root.path(), &dir_t0);
            let alias = root.join("alias");
            let (aid, _) = link::place(&kind, &real_dir, &alias, None).unwrap();
            journal.push(Entry {
                op: "link".into(),
                steps: vec![Step::Linked {
                    path: alias.clone(),
                    identity: aid,
                    source: real_dir.clone(),
                    kind: kind.clone(),
                }],
            });
            let link_path = alias.join("one");
            let (lid, _) = link::place(&LinkKind::Hard, &source, &link_path, None).unwrap();
            journal.push(Entry {
                op: "link".into(),
                steps: vec![Step::Linked {
                    path: link_path.clone(),
                    identity: lid,
                    source,
                    kind: LinkKind::Hard,
                }],
            });

            journal.undo().unwrap();
            journal.undo().unwrap();
            journal.undo().unwrap();
            let _bump = root.dir("bump_dir");

            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "mkdir",
                "{mode:?} {kind:?}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "link",
                "{mode:?} {kind:?}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "link",
                "{mode:?} {kind:?}"
            );
            assert_eq!(std::fs::read_to_string(&link_path).unwrap(), "mine");
        }
    }

    // Existing disk alias -> A, then pending Trashed alias -> Linked alias -> B -> Linked alias/one must NOT match A!
    let root = TestDir::new("undorebase-r4-retarget-sym");
    let dir_a = root.dir("A");
    let dir_b = root.dir("B");
    let alias = root.join("alias");
    symlink(&dir_a, &alias).unwrap();
    let (d40, d41) = (dir(40), dir(41));
    let make_redo = || {
        vec![
            Replay::from_steps(
                "link-in-b".into(),
                vec![(
                    Step::Linked {
                        path: alias.join("one"),
                        identity: link_id(3),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((alias.clone(), link_id(2))),
                    Some(d40.clone()),
                )],
            ),
            Replay::from_steps(
                "relink".into(),
                vec![(
                    Step::Linked {
                        path: alias.clone(),
                        identity: link_id(2),
                        source: dir_b.clone(),
                        kind: LinkKind::Absolute,
                    },
                    Some(dir(55)),
                    Some((root.path().to_path_buf(), dir(1))),
                    Some(dir(1)),
                )],
            ),
            Replay::from_steps(
                "trash-alias".into(),
                vec![(
                    Step::Trashed(crate::backend::trash::Entry {
                        original: alias.clone(),
                        uri: "trash:///alias".into(),
                        before: vec![],
                        trashed_at: String::new(),
                        folder: None,
                    }),
                    Some(link_id(1)),
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_redo(),
            &[(vec![], vec![(dir_a.clone(), d40.clone(), d41.clone())])],
        );
        assert_eq!(
            steps[0][0].3.as_ref(),
            Some(&d40),
            "{mode:?}: retargeted alias -> B must NOT resolve to A"
        );
    }
}
