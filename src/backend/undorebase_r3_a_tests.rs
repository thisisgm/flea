// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Moving B -> D and A -> B must expire B's old recreated association so pending copy of B ends at 41a (not 42a).
#[test]
fn r3_reused_vacated_name_expires_old_owner_across_all_modes() {
    let (id40, id41, id42, id41a, id42a) = (reg(40), reg(41), reg(42), reg_t(41, 1), reg_t(42, 1));
    // Stack bottom -> top (execution order is top -> bottom):
    // 0: Copy B -> C, 1: Move A -> B, 2: Move B -> D.
    let make_redo = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/r/B"),
                        to: PathBuf::from("/r/C"),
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
                "move".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/r/A"),
                        to: PathBuf::from("/r/B"),
                        before: id40.clone(),
                        after: id40.clone(),
                        rename_fat: false,
                    },
                    Some(id40.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "move".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/r/B"),
                        to: PathBuf::from("/r/D"),
                        before: id41.clone(),
                        after: id41.clone(),
                        rename_fat: false,
                    },
                    Some(id41.clone()),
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
            &[
                (
                    vec![],
                    vec![(PathBuf::from("/r/A"), id40.clone(), id41.clone())],
                ),
                (
                    vec![],
                    vec![(PathBuf::from("/r/B"), id41.clone(), id42.clone())],
                ),
                (vec![(id42.clone(), id42a.clone())], vec![]),
                (vec![(id41.clone(), id41a.clone())], vec![]),
            ],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&id41a),
            "{mode:?}: copy B input must end at 41a, not 42a"
        );
        let Step::Copied { source, .. } = &steps[0][0].0 else {
            panic!()
        };
        assert_eq!(
            source, &id41a,
            "{mode:?}: copy B source must end at 41a, not 42a"
        );
    }

    // Overwriting move from unrelated file whose identity misses names_redo must still expire stale recreated target.
    let make_overwrite = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/r/B"),
                        to: PathBuf::from("/r/C"),
                        source: id41.clone(),
                        created: reg(98),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(id41.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "move".into(),
                vec![(
                    Step::Moved {
                        from: PathBuf::from("/r/unrelated"),
                        to: PathBuf::from("/r/B"),
                        before: reg(77),
                        after: reg(77),
                        rename_fat: false,
                    },
                    Some(reg(77)),
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_overwrite(),
            &[(
                vec![],
                vec![(PathBuf::from("/r/B"), id41.clone(), id42.clone())],
            )],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&id41),
            "{mode:?}: unrelated overwrite expires stale /r/B"
        );
    }

    // Post-step expiry on Trashed and MadeFile vacates/replaces prior recreated association.
    let make_vacate = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/r/B"),
                        to: PathBuf::from("/r/C"),
                        source: id41.clone(),
                        created: reg(97),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(id41.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "trash".into(),
                vec![(
                    Step::Trashed(crate::backend::trash::Entry {
                        original: PathBuf::from("/r/B"),
                        uri: "trash:///B".into(),
                        before: vec![],
                        trashed_at: String::new(),
                        folder: None,
                    }),
                    Some(reg(88)),
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_vacate(),
            &[(
                vec![],
                vec![(PathBuf::from("/r/B"), id41.clone(), id42.clone())],
            )],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&id41),
            "{mode:?}: Trashed /r/B expires /r/B for later steps"
        );
    }

    let make_recreate_path = || {
        vec![
            Replay::from_steps(
                "copy".into(),
                vec![(
                    Step::Copied {
                        from: PathBuf::from("/r/B"),
                        to: PathBuf::from("/r/C"),
                        source: id41.clone(),
                        created: reg(96),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(id41.clone()),
                    None,
                    None,
                )],
            ),
            Replay::from_steps(
                "newfile".into(),
                vec![(
                    Step::MadeFile {
                        path: PathBuf::from("/r/B"),
                        identity: reg(87),
                    },
                    None,
                    None,
                    None,
                )],
            ),
        ]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_recreate_path(),
            &[(
                vec![],
                vec![(PathBuf::from("/r/B"), id41.clone(), id42.clone())],
            )],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&id41),
            "{mode:?}: MadeFile /r/B expires prior /r/B for later steps"
        );
    }
}
