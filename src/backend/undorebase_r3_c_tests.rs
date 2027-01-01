// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

fn listed_copy(files: Vec<String>, dest: PathBuf, history: PathBuf) -> Entry {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: Policy::default(),
    };
    run_transfer_listed(
        1,
        false,
        files,
        dest,
        AtomicBool::new(false).into(),
        tx,
        checks,
        Some(history),
    );
    rx.iter()
        .find_map(|msg| {
            if let OpMsg::TransferDone { entry, .. } = msg {
                Some(entry)
            } else {
                None
            }
        })
        .unwrap()
}

// Listed copies must rebase at their own replay position after both single-file and ancestor-dir renames.
#[test]
fn r3_listed_copy_rebases_at_replay_position_after_file_and_dir_renames() {
    const COUNT: usize = 700;
    for dir_rename in [false, true] {
        for mode in MODES {
            let root = TestDir::new("undorebase-r3-listed");
            let history = root.join("history");
            root.dir("src");
            let dir_a = root.dir("a");
            let dir_b = root.dir("b");
            let src_paths: Vec<String> = (0..COUNT)
                .map(|n| {
                    root.file(&format!("src/f{n:04}"), &format!("body-{n}"))
                        .to_string_lossy()
                        .into()
                })
                .collect();
            let mut journal = Journal::new();
            if !matches!(mode, Mode::Local) {
                journal.attach_test_shared(history.clone());
            }

            // Op 1: listed copy 700 files into `a` (or `a/sub` for ancestor dir rename so `a`'s own mtime stays stable).
            let copy1_dest = if dir_rename {
                root.dir("a/sub")
            } else {
                dir_a.clone()
            };
            let copy1 = listed_copy(src_paths, copy1_dest, history.clone());
            journal.push(copy1);

            // Op 2: rename `a/f0400` -> `a/renamed`, or rename ancestor dir `a` -> `a2`.
            let (second_src_dir, renamed_name) = if dir_rename {
                let dir_a2 = root.join("a2");
                let before = ItemIdentity::inspect(&dir_a).unwrap();
                std::fs::rename(&dir_a, &dir_a2).unwrap();
                let after = ItemIdentity::inspect(&dir_a2).unwrap();
                journal.push(Entry {
                    op: "rename".into(),
                    steps: vec![Step::Moved {
                        from: dir_a.clone(),
                        to: dir_a2.clone(),
                        before,
                        after,
                        rename_fat: false,
                    }],
                });
                (dir_a2.join("sub"), "f0400")
            } else {
                let from = dir_a.join("f0400");
                let to = dir_a.join("renamed");
                let before = ItemIdentity::inspect(&from).unwrap();
                std::fs::rename(&from, &to).unwrap();
                let after = ItemIdentity::inspect(&to).unwrap();
                journal.push(Entry {
                    op: "rename".into(),
                    steps: vec![Step::Moved {
                        from,
                        to,
                        before,
                        after,
                        rename_fat: false,
                    }],
                });
                (dir_a.clone(), "renamed")
            };

            // Op 3: listed copy 700 files from `a` (with `renamed`) or `a2` into `b`.
            let second_paths: Vec<String> = (0..COUNT)
                .map(|n| {
                    let name = if !dir_rename && n == 400 {
                        "renamed".to_string()
                    } else {
                        format!("f{n:04}")
                    };
                    second_src_dir.join(name).to_string_lossy().into()
                })
                .collect();
            let copy2 = listed_copy(second_paths, dir_b.clone(), history.clone());
            journal.push(copy2);

            // Undo all 3, then advance clock slightly / recreate a dummy file to ensure fresh identities on redo.
            journal.undo().unwrap();
            journal.undo().unwrap();
            journal.undo().unwrap();
            let _bump = root.file("bump_inode", "z");

            // Redo all 3: Op 1 recreates `a/*`, Op 2 renames file or dir, Op 3 listed-copies into `b`.
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "copy",
                "op1 {mode:?} dir={dir_rename}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "rename",
                "op2 {mode:?} dir={dir_rename}"
            );
            assert_eq!(
                redo_with_mode(mode, &history, &mut journal),
                "copy",
                "op3 {mode:?} dir={dir_rename}"
            );
            assert_eq!(
                std::fs::read_to_string(dir_b.join(renamed_name)).unwrap(),
                "body-400"
            );
            assert_eq!(
                std::fs::read_to_string(dir_b.join("f0699")).unwrap(),
                "body-699"
            );
        }
    }
}
