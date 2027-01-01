// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Trashing a previously probed symlink and recreating it with the same target (via Linked or Copied)
// must stay live in the unified trie so Capture discovers P/inner -> A on the subsequent copy across all 3 modes.
#[test]
fn r6_trash_then_recreate_probed_symlink_discovers_inner_symlink() {
    for via_copy in [false, true] {
        for mode in MODES {
            let root = TestDir::new("undorebase-r6-trash-recreate-sym");
            let history = root.join("history");
            let dir_a = root.dir("A");
            let dir_p = root.dir("P");
            let src_dir = root.dir("src");
            let out = root.dir("out");
            symlink(&dir_a, dir_p.join("inner")).unwrap();
            let p_other = root.file("P/other", "o");
            let alias = root.join("alias");
            symlink(&dir_p, &alias).unwrap();
            let src_alias = src_dir.join("alias");
            if via_copy {
                symlink(&dir_p, &src_alias).unwrap();
            }

            let f0 = ItemIdentity::from_parts(
                7,
                5001,
                0o100000,
                1,
                (1_700_000_000, 0),
                (1_700_000_000, 0),
                None,
            );
            let f1 = ItemIdentity::from_parts(
                7,
                5002,
                0o100000,
                1,
                (1_700_000_000, 0),
                (1_700_000_000, 0),
                None,
            );
            let alias_id = ItemIdentity::inspect(&alias).unwrap();
            let other_id = ItemIdentity::inspect(&p_other).unwrap();
            let p_id = ItemIdentity::inspect(&dir_p).unwrap();
            let root_id = ItemIdentity::inspect(root.path()).unwrap();
            let out_id = ItemIdentity::inspect(&out).unwrap();
            let recreate_step = if via_copy {
                let sid = ItemIdentity::inspect(&src_alias).unwrap();
                Replay::from_steps(
                    "copy-alias".into(),
                    vec![(
                        copied_as(&src_alias, &alias, sid.clone(), alias_id.clone()),
                        Some(sid),
                        Some((root.path().to_path_buf(), root_id.clone())),
                        None,
                    )],
                )
            } else {
                Replay::from_steps(
                    "link-alias".into(),
                    vec![(
                        Step::Linked {
                            path: alias.clone(),
                            identity: alias_id.clone(),
                            source: dir_p.clone(),
                            kind: LinkKind::Absolute,
                        },
                        Some(p_id.clone()),
                        Some((root.path().to_path_buf(), root_id.clone())),
                        Some(root_id.clone()),
                    )],
                )
            };
            // Stack order: oldest redo at index 0 (runs last), newest redo at top (runs first).
            let redos = vec![
                Replay::from_steps(
                    "copy-f".into(),
                    vec![(
                        copied_as(
                            &alias.join("inner/f"),
                            &out.join("f"),
                            f0.clone(),
                            f0.clone(),
                        ),
                        Some(f0.clone()),
                        Some((out.clone(), out_id.clone())),
                        None,
                    )],
                ),
                recreate_step,
                Replay::from_steps(
                    "trash-alias".into(),
                    vec![(
                        Step::Trashed(crate::backend::trash::Entry {
                            original: alias.clone(),
                            uri: "trash:///alias".into(),
                            before: Vec::new(),
                            trashed_at: String::new(),
                            folder: None,
                        }),
                        Some(alias_id.clone()),
                        None,
                        None,
                    )],
                ),
                Replay::from_steps(
                    "copy-other".into(),
                    vec![(
                        copied_as(
                            &alias.join("other"),
                            &out.join("other"),
                            other_id.clone(),
                            other_id.clone(),
                        ),
                        Some(other_id.clone()),
                        Some((out.clone(), out_id)),
                        None,
                    )],
                ),
            ];

            let file_a = dir_a.join("f");
            if matches!(mode, Mode::Local) {
                let mut journal = Journal::new();
                for r in redos {
                    journal.test_push_redo(r);
                }
                journal.test_rebase_redone(&[], &[(file_a, f0.clone(), f1.clone())]);
                let saved = journal.test_redo_steps(0).unwrap();
                assert_eq!(
                    saved[0].1.as_ref(),
                    Some(&f1),
                    "via_copy={via_copy} Local: Op 5 input updated to F1"
                );
            } else {
                let shared = Shared::at(history.clone()).unwrap();
                let doc = Doc {
                    undo: vec![],
                    redo: redos.into_iter().map(StoredRedo::Ok).collect(),
                    push_gen: 1,
                    job_gen: 1,
                };
                let mut text = render(&encode(&doc));
                if matches!(mode, Mode::SharedFallback) {
                    text = format!(" {}", text.trim_start());
                }
                std::fs::write(history.join(JOURNAL_FILE), text).unwrap();
                undoprobe::reset();
                finish_redone(
                    &shared,
                    Entry {
                        op: "newfile".into(),
                        steps: vec![Step::MadeFile {
                            path: file_a.clone(),
                            identity: f1.clone(),
                        }],
                    },
                    &[],
                    &[(CompactPath::from_path(&file_a), f0, f1.clone())],
                    &[],
                    false,
                )
                .unwrap();
                let counts = undoprobe::snapshot();
                assert_eq!(
                    counts.locked_read_links, 0,
                    "via_copy={via_copy} {mode:?}: zero read_link under lock"
                );
                assert_eq!(
                    counts.locked_disk_lstats, 0,
                    "via_copy={via_copy} {mode:?}: zero disk lstat under lock"
                );
                assert_eq!(
                    counts.locked_list_lstats, 0,
                    "via_copy={via_copy} {mode:?}: zero list lstat under lock"
                );
                assert_eq!(
                    counts.decodes,
                    if matches!(mode, Mode::SharedFallback) {
                        2
                    } else {
                        1
                    }
                );
                let after =
                    decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
                let StoredRedo::Ok(r) = &after.redo[0] else {
                    panic!()
                };
                assert_eq!(
                    r.steps_data().1[0].1.as_ref(),
                    Some(&f1),
                    "via_copy={via_copy} {mode:?}: Op 5 input updated to F1"
                );
            }
        }
    }
}

// Probing W2/D1/sub caches D1/sub -> P in DiskLinks; copying W3/D1/sub -> dst/alias from a second copy of D1
// must still populate W3/D1/sub in the trie so dst/alias carries target P and discovers P/inner -> A.
#[test]
fn r6_second_copied_dir_cached_disk_symlink_carries_target() {
    for mode in MODES {
        let root = TestDir::new("undorebase-r6-second-copy-dir");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dir_p = root.dir("P");
        let dir_d1 = root.dir("D1");
        let wrap2 = root.dir("W2");
        let wrap3 = root.dir("W3");
        let dst = root.dir("dst");
        let out = root.dir("out");
        symlink(&dir_a, dir_p.join("inner")).unwrap();
        let _px = root.file("P/x", "px");
        symlink(&dir_p, dir_d1.join("sub")).unwrap();
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        // Op 1: Create A/f (F0).
        let (file_a, made_id) = crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: made_id.clone(),
            }],
        });

        // Op 2: Copy D1 -> W2/D1 via real directory transfer (creates undoable copy manifest).
        journal.push(listed_copy(
            vec![dir_d1.to_string_lossy().into()],
            wrap2.clone(),
            history.clone(),
        ));
        let dir_d2 = wrap2.join("D1");

        // Op 3: Copy D1 -> W3/D1 via real directory transfer.
        journal.push(listed_copy(
            vec![dir_d1.to_string_lossy().into()],
            wrap3.clone(),
            history.clone(),
        ));
        let dir_d3 = wrap3.join("D1");

        // Op 4: Copy W2/D1/sub/x -> out/x (probes D1/sub -> P into DiskLinks via W2/D1/sub).
        let x_src = dir_d2.join("sub/x");
        let x_dst = out.join("x");
        let xsid = ItemIdentity::inspect(&x_src).unwrap();
        std::fs::copy(&x_src, &x_dst).unwrap();
        let xcid = ItemIdentity::inspect(&x_dst).unwrap();
        journal.push(Entry {
            op: "copy-x".into(),
            steps: vec![copied_as(&x_src, &x_dst, xsid, xcid)],
        });

        // Op 5: Copy W3/D1/sub -> dst/alias (inline symlink copy hitting cached D1/sub -> P).
        let d3_sub = dir_d3.join("sub");
        let dst_alias = dst.join("alias");
        let ssid = ItemIdentity::inspect(&d3_sub).unwrap();
        symlink(std::fs::read_link(&d3_sub).unwrap(), &dst_alias).unwrap();
        let scid = ItemIdentity::inspect(&dst_alias).unwrap();
        journal.push(Entry {
            op: "copy-alias".into(),
            steps: vec![copied_as(&d3_sub, &dst_alias, ssid, scid)],
        });

        // Op 6: Copy dst/alias/inner/f -> out/f.
        let f_src = dst_alias.join("inner/f");
        let f_dst = out.join("f");
        let fsid = ItemIdentity::inspect(&f_src).unwrap();
        std::fs::copy(&f_src, &f_dst).unwrap();
        let fcid = ItemIdentity::inspect(&f_dst).unwrap();
        journal.push(Entry {
            op: "copy-f".into(),
            steps: vec![copied_as(&f_src, &f_dst, fsid, fcid)],
        });

        for _ in 0..6 {
            journal.undo().unwrap();
        }
        ensure_distinct_identity(&dir_a, &made_id);

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "newfile",
            "{mode:?}"
        );
        let new_f_id = ItemIdentity::inspect(&file_a).unwrap();
        assert_ne!(
            new_f_id, made_id,
            "{mode:?}: recreated A/f must hold distinct identity F1"
        );
        assert!(
            !made_id.unchanged_for_move(&new_f_id),
            "{mode:?}: F0 must not match F1 without rebasing"
        );
        assert_eq!(
            oldest_redo_first_input(mode, &history, &journal, false),
            new_f_id,
            "{mode:?}: Op 6 input must be rebased to F1 via D1/sub -> W3/D1/sub -> dst/alias -> P/inner"
        );
    }
}
