// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Ancestor directory move translates descendants at path-component boundaries, including non-UTF-8 bytes.
#[test]
fn r3_ancestor_dir_move_translates_descendants_and_respects_boundaries() {
    let (f_old, f_new) = (reg(50), reg(51));
    let (sub_old, sub_new) = (dir(60), dir(61));
    let (extra_old, extra_new) = (reg(70), reg(71));
    let raw_leaf = OsStr::from_bytes(b"raw_\xff\xfe");
    let raw_from = PathBuf::from("/root/A/sub").join(raw_leaf);
    let raw_to = PathBuf::from("/root/B/sub").join(raw_leaf);
    let (raw_old, raw_new) = (reg(80), reg(81));

    // Execution order (top -> bottom):
    // 3: Move /root/A -> /root/B (dir A's own identity 10 is NOT in names_redo!)
    // 2: Copy /root/B/sub/f -> /root/out1 (and non-UTF-8 /root/B/sub/raw_\xff\xfe -> /root/out2)
    // 1: Move /root/A_dir -> /root/A_dir2
    // 0: MadeFile /root/A_dir2/sub/x (parent /root/A_dir2/sub) + Copy /root/A_extra/f (must NOT move to /root/B_extra!)
    let make_redo = || {
        vec![
            Replay::from_steps(
                "make-and-copy".into(),
                vec![
                    (
                        Step::MadeFile {
                            path: PathBuf::from("/root/A_dir2/sub/x"),
                            identity: reg(90),
                        },
                        None,
                        Some((PathBuf::from("/root/A_dir2/sub"), sub_old.clone())),
                        None,
                    ),
                    (
                        Step::Copied {
                            from: PathBuf::from("/root/A_extra/f"),
                            to: PathBuf::from("/root/out3"),
                            source: extra_old.clone(),
                            created: reg(91),
                            manifest: None,
                            manifest_nonce: None,
                            merge: false,
                            rename_fat: false,
                        },
                        Some(extra_old.clone()),
                        None,
                        None,
                    ),
                ],
            ),
            Replay::from_steps(
                "move-dir2".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/root/A_dir"),
                        to: PathBuf::from("/root/A_dir2"),
                        before: dir(11),
                        after: dir(11),
                        rename_fat: false,
                    },
                    Some(dir(11)),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "copy-moved".into(),
                vec![
                    (
                        Step::Copied {
                            from: PathBuf::from("/root/B/sub/f"),
                            to: PathBuf::from("/root/out1"),
                            source: f_old.clone(),
                            created: reg(92),
                            manifest: None,
                            manifest_nonce: None,
                            merge: false,
                            rename_fat: false,
                        },
                        Some(f_old.clone()),
                        None,
                        None,
                    ),
                    (
                        Step::Copied {
                            from: raw_to.clone(),
                            to: PathBuf::from("/root/out2"),
                            source: raw_old.clone(),
                            created: reg(93),
                            manifest: None,
                            manifest_nonce: None,
                            merge: false,
                            rename_fat: false,
                        },
                        Some(raw_old.clone()),
                        None,
                        None,
                    ),
                ],
            ),
            Replay::from_steps(
                "move-dir".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/root/A"),
                        to: PathBuf::from("/root/B"),
                        before: dir(10),
                        after: dir(10),
                        rename_fat: false,
                    },
                    Some(dir(10)),
                    None,
                    None,
                )],
            ),
        ]
    };
    let recreated = vec![
        (PathBuf::from("/root/A/sub/f"), f_old.clone(), f_new.clone()),
        (raw_from, raw_old.clone(), raw_new.clone()),
        (
            PathBuf::from("/root/A_dir/sub"),
            sub_old.clone(),
            sub_new.clone(),
        ),
        (
            PathBuf::from("/root/A_extra/f"),
            extra_old.clone(),
            extra_new.clone(),
        ),
    ];
    for mode in MODES {
        // Test component-boundary negative control: Move /root/A -> /root/B must NOT move /root/A_extra/f!
        // Since /root/A_extra/f was NOT moved, /root/A_extra/f still matches extra_old -> extra_new at /root/A_extra/f.
        let steps = run_finishes(mode, make_redo(), &[(vec![], recreated.clone())]);
        assert_eq!(
            steps[2][0].1.as_ref(),
            Some(&f_new),
            "{mode:?}: /root/B/sub/f follows ancestor dir move"
        );
        assert_eq!(
            steps[2][1].1.as_ref(),
            Some(&raw_new),
            "{mode:?}: raw non-UTF-8 descendant follows dir move"
        );
        assert_eq!(
            steps[0][0].2.as_ref().map(|(_, i)| i),
            Some(&sub_new),
            "{mode:?}: MadeFile parent follows /root/A_dir -> /root/A_dir2"
        );
        assert_eq!(
            steps[0][1].1.as_ref(),
            Some(&extra_new),
            "{mode:?}: /root/A_extra/f stays at /root/A_extra/f"
        );
    }

    // Also verify /root/B_extra/f does NOT falsely match /root/A_extra/f after Move /root/A -> /root/B.
    let neg_redo = || {
        vec![
            Replay::from_steps(
                "copy-neg".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/root/B_extra/f"),
                        to: PathBuf::from("/root/out4"),
                        source: extra_old.clone(),
                        created: reg(94),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(extra_old.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "move-dir".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/root/A"),
                        to: PathBuf::from("/root/B"),
                        before: dir(10),
                        after: dir(10),
                        rename_fat: false,
                    },
                    Some(dir(10)),
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            neg_redo(),
            &[(
                vec![],
                vec![(
                    PathBuf::from("/root/A_extra/f"),
                    extra_old.clone(),
                    extra_new.clone(),
                )],
            )],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&extra_old),
            "{mode:?}: /root/A -> /root/B must not translate /root/A_extra"
        );
    }
}

// Step::Linked through a symlinked parent follows recreated target dir, while rejecting unrelated recycled dirs.
#[test]
fn r3_linked_through_symlinked_parent_follows_target_and_rejects_unrelated() {
    for mode in MODES {
        for relative in [false, true] {
            let root = TestDir::new("undorebase-r3-symlink-parent");
            let source = root.file("source", "mine");
            let history = root.join("undo");
            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }

            let (real_dir, mkdir_steps) =
                crate::backend::newfolder::mkdir(root.path(), "").unwrap();
            journal.push(Entry {
                op: "mkdir".into(),
                steps: mkdir_steps,
            });
            let alias = root.join("alias");
            if relative {
                symlink(real_dir.file_name().unwrap(), &alias).unwrap();
            } else {
                symlink(&real_dir, &alias).unwrap();
            }
            let link_path = alias.join("one");
            let (identity, _) = link::place(&LinkKind::Hard, &source, &link_path, None).unwrap();
            journal.push(Entry {
                op: "link".into(),
                steps: vec![Step::Linked {
                    path: link_path.clone(),
                    identity,
                    source,
                    kind: LinkKind::Hard,
                }],
            });

            journal.undo().unwrap();
            journal.undo().unwrap();
            assert!(!real_dir.exists());

            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "mkdir",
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

    // Negative control: unrelated dir (and symlink to unrelated dir) with recycled inode from /root/A must NOT match.
    let root = TestDir::new("undorebase-r3-symlink-neg");
    let dir_a = root.dir("A");
    let unrelated = root.dir("unrelated");
    let alias_a = root.join("alias_a");
    let alias_unrelated = root.join("alias_unrelated");
    symlink(&dir_a, &alias_a).unwrap();
    symlink(&unrelated, &alias_unrelated).unwrap();
    let (d40, d41) = (dir(40), dir(41));
    let make_redo = || {
        vec![Replay::from_steps(
            "link".into(),
            vec![
                (
                    Step::Linked {
                        path: alias_a.join("l1"),
                        identity: link_id(1),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((alias_a.clone(), link_id(2))),
                    Some(d40.clone()),
                ),
                (
                    Step::Linked {
                        path: unrelated.join("l2"),
                        identity: link_id(3),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((unrelated.clone(), d40.clone())),
                    Some(d40.clone()),
                ),
                (
                    Step::Linked {
                        path: alias_unrelated.join("l3"),
                        identity: link_id(4),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((alias_unrelated.clone(), link_id(5))),
                    Some(d40.clone()),
                ),
            ],
        )]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_redo(),
            &[(vec![], vec![(dir_a.clone(), d40.clone(), d41.clone())])],
        );
        assert_eq!(
            steps[0][0].3.as_ref(),
            Some(&d41),
            "{mode:?}: alias -> A follows recreated A"
        );
        assert_eq!(
            steps[0][1].3.as_ref(),
            Some(&d40),
            "{mode:?}: unrelated dir with recycled inode stays untouched"
        );
        assert_eq!(
            steps[0][2].3.as_ref(),
            Some(&d40),
            "{mode:?}: alias -> unrelated stays untouched"
        );
    }

    // Dangling symlink pointing to a future move destination (/root/X -> /root/future_B) still resolves cleanly.
    let future_b = root.join("future_B");
    let dangling = root.join("dangling_alias");
    symlink(&future_b, &dangling).unwrap();
    let dir_x = root.join("dir_X");
    let dangling_redo = || {
        vec![
            Replay::from_steps(
                "link".into(),
                vec![(
                    Step::Linked {
                        path: dangling.join("l"),
                        identity: link_id(6),
                        source: root.join("s"),
                        kind: LinkKind::Hard,
                    },
                    Some(reg(9)),
                    Some((dangling.clone(), link_id(7))),
                    Some(d40.clone()),
                )],
            ),
            Replay::from_steps(
                "move".into(),
                vec![(
                    Step::Moved {
                        from: dir_x.clone(),
                        to: future_b.clone(),
                        before: d40.clone(),
                        after: d40.clone(),
                        rename_fat: false,
                    },
                    Some(d40.clone()),
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            dangling_redo(),
            &[(vec![], vec![(dir_x.clone(), d40.clone(), d41.clone())])],
        );
        assert_eq!(
            steps[0][0].3.as_ref(),
            Some(&d41),
            "{mode:?}: dangling alias -> future_B follows moved recreated X"
        );
    }
}
