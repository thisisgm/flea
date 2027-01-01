// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Pending parent link (alias -> P) AND moved relative symlink (old/alias with target "P" -> alias)
// must discover existing inner symlink P/inner -> A through the evolving view for inline and listed copies.
#[test]
fn r5_pending_parent_and_moved_relative_link_discover_inner_symlink() {
    for moved_rel in [false, true] {
        for listed in [false, true] {
            for mode in MODES {
                let root = TestDir::new("undorebase-r5-inner-sym");
                let history = root.join("history");
                let dir_a = root.dir("A");
                let dir_p = root.dir("P");
                let out = root.dir("out");
                symlink(&dir_a, dir_p.join("inner")).unwrap();
                let alias = root.join("alias");
                let old_dir = root.dir("old");
                let old_alias = old_dir.join("alias");
                if moved_rel {
                    symlink("P", &old_alias).unwrap();
                }
                let mut journal = Journal::new();
                if !matches!(mode, Mode::Local) {
                    journal.attach_test_shared(history.clone());
                }

                let (file_a, made_id) =
                    crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
                journal.push(Entry {
                    op: "newfile".into(),
                    steps: vec![Step::MadeFile {
                        path: file_a,
                        identity: made_id,
                    }],
                });

                let op2_name = if moved_rel {
                    let before = ItemIdentity::inspect(&old_alias).unwrap();
                    std::fs::rename(&old_alias, &alias).unwrap();
                    let after = ItemIdentity::inspect(&alias).unwrap();
                    journal.push(Entry {
                        op: "move".into(),
                        steps: vec![Step::Moved {
                            from: old_alias.clone(),
                            to: alias.clone(),
                            before,
                            after,
                            rename_fat: false,
                        }],
                    });
                    "move"
                } else {
                    let (aid, _) = link::place(&LinkKind::Absolute, &dir_p, &alias, None).unwrap();
                    journal.push(Entry {
                        op: "link".into(),
                        steps: vec![Step::Linked {
                            path: alias.clone(),
                            identity: aid,
                            source: dir_p.clone(),
                            kind: LinkKind::Absolute,
                        }],
                    });
                    "link"
                };

                if listed {
                    let mut paths = vec![alias.join("inner/f").to_string_lossy().into_owned()];
                    for n in 1..600 {
                        root.file(&format!("A/x{n:04}"), "x");
                        // Mix common-base alias/inner/* (first 598) with an explicit A/x0599 source.
                        let p = if n < 599 {
                            alias.join(format!("inner/x{n:04}"))
                        } else {
                            dir_a.join(format!("x{n:04}"))
                        };
                        paths.push(p.to_string_lossy().into_owned());
                    }
                    journal.push(listed_copy(paths, out.clone(), history.clone()));
                } else {
                    let src = alias.join("inner/f");
                    let dst = out.join("f");
                    let sid = ItemIdentity::inspect(&src).unwrap();
                    std::fs::copy(&src, &dst).unwrap();
                    let cid = ItemIdentity::inspect(&dst).unwrap();
                    journal.push(Entry {
                        op: "copy".into(),
                        steps: vec![copied_as(&src, &dst, sid, cid)],
                    });
                }

                journal.undo().unwrap();
                journal.undo().unwrap();
                journal.undo().unwrap();
                let _bump = root.file("bump", "z");

                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "newfile",
                    "rel={moved_rel} list={listed} {mode:?}"
                );
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    op2_name,
                    "rel={moved_rel} list={listed} {mode:?}"
                );
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "copy",
                    "rel={moved_rel} list={listed} {mode:?}"
                );
                assert!(
                    out.join("f").exists(),
                    "rel={moved_rel} list={listed} {mode:?}: out/f copied"
                );
            }
        }
    }
}

// Copying a directory symlink (absolute or relative, inline or 600-file listed) preserves its raw target text
// in the virtual view so subsequent copies through dst/alias/f rebase cleanly (interpreting relative text from dst).
#[test]
fn r5_copied_dir_symlink_preserves_target_abs_and_rel_inline_and_listed() {
    for relative in [false, true] {
        for listed in [false, true] {
            for mode in MODES {
                let root = TestDir::new("undorebase-r5-copy-sym");
                let history = root.join("history");
                let src_dir = root.dir("src");
                let dst_dir = root.dir("dst");
                let dir_a = if relative {
                    root.dir("dst/sub")
                } else {
                    root.dir("A")
                };
                let out = root.dir("out");
                let src_alias = src_dir.join("alias");
                // Relative target "sub" is dangling under src/ and resolves to dst/sub ONLY from its new parent dst/.
                if relative {
                    symlink("sub", &src_alias).unwrap();
                } else {
                    symlink(&dir_a, &src_alias).unwrap();
                }
                let mut journal = Journal::new();
                if !matches!(mode, Mode::Local) {
                    journal.attach_test_shared(history.clone());
                }

                let (file_a, made_id) =
                    crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
                journal.push(Entry {
                    op: "newfile".into(),
                    steps: vec![Step::MadeFile {
                        path: file_a,
                        identity: made_id,
                    }],
                });

                if listed {
                    let mut paths = vec![src_alias.to_string_lossy().into_owned()];
                    for n in 1..600 {
                        paths.push(
                            root.file(&format!("src/pad{n:04}"), "p")
                                .to_string_lossy()
                                .into(),
                        );
                    }
                    journal.push(listed_copy(paths, dst_dir.clone(), history.clone()));
                } else {
                    let dst_alias = dst_dir.join("alias");
                    let sid = ItemIdentity::inspect(&src_alias).unwrap();
                    symlink(std::fs::read_link(&src_alias).unwrap(), &dst_alias).unwrap();
                    let cid = ItemIdentity::inspect(&dst_alias).unwrap();
                    journal.push(Entry {
                        op: "copy".into(),
                        steps: vec![copied_as(&src_alias, &dst_alias, sid, cid)],
                    });
                }

                let dst_f_src = dst_dir.join("alias/f");
                let out_f = out.join("f");
                let sid = ItemIdentity::inspect(&dst_f_src).unwrap();
                std::fs::copy(&dst_f_src, &out_f).unwrap();
                let cid = ItemIdentity::inspect(&out_f).unwrap();
                journal.push(Entry {
                    op: "copy".into(),
                    steps: vec![copied_as(&dst_f_src, &out_f, sid, cid)],
                });

                journal.undo().unwrap();
                journal.undo().unwrap();
                journal.undo().unwrap();
                let _bump = root.file("bump", "z");

                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "newfile",
                    "rel={relative} list={listed} {mode:?}"
                );
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "copy",
                    "rel={relative} list={listed} {mode:?}"
                );
                assert_eq!(
                    redo_with_mode(mode, &history, &mut journal),
                    "copy",
                    "rel={relative} list={listed} {mode:?}"
                );
                assert!(
                    out_f.exists(),
                    "rel={relative} list={listed} {mode:?}: out/f copied via dst/alias"
                );
            }
        }
    }
}
