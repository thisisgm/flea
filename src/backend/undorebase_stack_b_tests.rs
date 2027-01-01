// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

#[test]
fn madefile_moved_copied_stack_follows_move_and_ignores_unrelated_recycled_recreate() {
    let (id40, id41, id42) = (reg(40), reg(41), reg(42));
    // Execution order is redo.rev(): index 2 (Moved /a/one -> /a/moved), index 1 (multi-step Moved /a/moved -> /a/final + Copied), index 0 (Copied /a/final -> /a/copy).
    let make_redo = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/a/final"),
                        to: PathBuf::from("/a/copy"),
                        source: id40.clone(),
                        created: reg(99),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(id40.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "move-and-copy".into(),
                vec![
                    (
                        Step::Moved {
                            from: PathBuf::from("/a/moved"),
                            to: PathBuf::from("/a/final"),
                            before: id40.clone(),
                            after: id40.clone(),
                            rename_fat: false,
                        },
                        Some(id40.clone()),
                        None,
                        None,
                    ),
                    (
                        Step::Copied {
                            from: PathBuf::from("/a/final"),
                            to: PathBuf::from("/a/copy0"),
                            source: id40.clone(),
                            created: reg(98),
                            manifest: None,
                            manifest_nonce: None,
                            merge: false,
                            rename_fat: false,
                        },
                        Some(id40.clone()),
                        None,
                        None,
                    ),
                ],
            ),
            Replay::from_steps(
                "move".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/a/one"),
                        to: PathBuf::from("/a/moved"),
                        before: id40.clone(),
                        after: id40.clone(),
                        rename_fat: false,
                    },
                    Some(id40.clone()),
                    None,
                    None,
                )],
            ),
        ]
    };
    let check = |label: &str, redo: &[SavedSteps]| {
        // Index 2: Moved /a/one -> /a/moved has input, before, after all == 41.
        assert_eq!(redo[2][0].1.as_ref(), Some(&id41), "{label}: move 1 input");
        let Step::Moved { before, after, .. } = &redo[2][0].0 else {
            panic!("expected moved")
        };
        assert_eq!(
            (before, after),
            (&id41, &id41),
            "{label}: move 1 before/after"
        );
        // Index 1: multi-step Moved /a/moved -> /a/final + Copied /a/final -> /a/copy0 all == 41.
        assert_eq!(redo[1][0].1.as_ref(), Some(&id41), "{label}: move 2 input");
        let Step::Moved { before, after, .. } = &redo[1][0].0 else {
            panic!("expected moved")
        };
        assert_eq!(
            (before, after),
            (&id41, &id41),
            "{label}: move 2 before/after"
        );
        assert_eq!(
            redo[1][1].1.as_ref(),
            Some(&id41),
            "{label}: inline copy input"
        );
        // Index 0: later Copied /a/final -> /a/copy has input & source == 41 (not 42!).
        assert_eq!(
            redo[0][0].1.as_ref(),
            Some(&id41),
            "{label}: later copy input"
        );
        let Step::Copied { source, .. } = &redo[0][0].0 else {
            panic!("expected copied")
        };
        assert_eq!(source, &id41, "{label}: later copy source");
    };

    let local = run_local(
        vec![],
        make_redo(),
        &[
            (
                vec![],
                vec![(PathBuf::from("/a/one"), id40.clone(), id41.clone())],
            ),
            (
                vec![],
                vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
            ),
        ],
    );
    check("local", &local);

    let empty_push = Entry {
        op: "noop".into(),
        steps: vec![],
    };
    for mode in [SharedMode::Fast, SharedMode::Fallback] {
        let (_, redo) = run_shared(
            mode,
            vec![],
            make_redo(),
            &[
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/one"), id40.clone(), id41.clone())],
                ),
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/two"), id41.clone(), id42.clone())],
                ),
            ],
        );
        check(&format!("{mode:?}"), &redo);
    }
}

#[test]
fn parent_and_folder_references_isolate_recycled_dir_identities_across_finishes() {
    let (d10, d11, d12) = (dir(10), dir(11), dir(12));
    let make_redo = || {
        vec![Replay::from_steps(
            "link".into(),
            vec![(
                Step::Linked {
                    path: PathBuf::from("/a/one/link"),
                    identity: link(50),
                    source: PathBuf::from("/a/src"),
                    kind: LinkKind::Hard,
                },
                Some(reg(60)),
                Some((PathBuf::from("/a/one"), d10.clone())),
                Some(d10.clone()),
            )],
        )]
    };
    let check = |label: &str, redo: &[SavedSteps]| {
        assert_eq!(
            redo[0][0].2.as_ref().map(|(_, i)| i),
            Some(&d11),
            "{label}: parent stays d11"
        );
        assert_eq!(
            redo[0][0].3.as_ref(),
            Some(&d11),
            "{label}: folder stays d11"
        );
    };

    let local = run_local(
        vec![],
        make_redo(),
        &[
            (
                vec![],
                vec![(PathBuf::from("/a/one"), d10.clone(), d11.clone())],
            ),
            (
                vec![],
                vec![(PathBuf::from("/a/two"), d11.clone(), d12.clone())],
            ),
        ],
    );
    check("local", &local);

    let empty_push = Entry {
        op: "noop".into(),
        steps: vec![],
    };
    for mode in [SharedMode::Fast, SharedMode::Fallback] {
        let (_, redo) = run_shared(
            mode,
            vec![],
            make_redo(),
            &[
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/one"), d10.clone(), d11.clone())],
                ),
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/two"), d11.clone(), d12.clone())],
                ),
            ],
        );
        check(&format!("{mode:?}"), &redo);
    }
}

#[test]
fn moved_with_prior_before_ctime_forwards_recreated_input_to_copied_destination() {
    let at_ctime = |ino: u64, ctime: i64| {
        ItemIdentity::from_parts(
            7,
            ino,
            0o100000,
            16,
            (1_700_000_000, 0),
            (1_700_000_000 + ctime, 0),
            Some((1_700_000_000, 0)),
        )
    };
    let (id_t0, id_t1, id_t2, id_new, id_other) = (
        at_ctime(40, 0),
        at_ctime(40, 1),
        at_ctime(40, 2),
        at_ctime(41, 3),
        at_ctime(42, 4),
    );
    let make_redo = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/a/moved"),
                        to: PathBuf::from("/a/copy"),
                        source: id_t2.clone(),
                        created: reg(99),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(id_t2.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "move".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/a/one"),
                        to: PathBuf::from("/a/moved"),
                        before: id_t0.clone(),
                        after: id_t1.clone(),
                        rename_fat: false,
                    },
                    Some(id_t2.clone()),
                    None,
                    None,
                )],
            ),
        ]
    };
    let empty_push = Entry {
        op: "noop".into(),
        steps: vec![],
    };
    for mode in [SharedMode::Fast, SharedMode::Fallback] {
        let (_, redo) = run_shared(
            mode,
            vec![],
            make_redo(),
            &[
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/one"), id_t2.clone(), id_new.clone())],
                ),
                (
                    empty_push.clone(),
                    vec![],
                    vec![(PathBuf::from("/a/two"), id_new.clone(), id_other.clone())],
                ),
            ],
        );
        assert_eq!(
            redo[1][0].1.as_ref(),
            Some(&id_new),
            "{mode:?}: move input follows recreated /a/one"
        );
        assert_eq!(
            redo[0][0].1.as_ref(),
            Some(&id_new),
            "{mode:?}: copy at /a/moved follows input move"
        );
        let Step::Copied { source, .. } = &redo[0][0].0 else {
            panic!("expected copied")
        };
        assert_eq!(
            source, &id_new,
            "{mode:?}: copy source at /a/moved stays at id_new after /a/two recreate"
        );
    }
}
