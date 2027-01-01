// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Stable parent directory aliases rebase inline and 700-file listed copies
// (both common-base and explicit trailing source forms), while copying a symlink never follows its leaf.
#[test]
fn r4_stable_dir_alias_rebases_inline_and_listed_copy_without_following_leaf() {
    for mode in MODES {
        let root = TestDir::new("undorebase-r4-alias-inline");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let out = root.dir("out");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let (file_a, made_id) = crate::backend::menu_actions::create_file(&dir_a, "f").unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: made_id,
            }],
        });
        let alias_f = alias.join("f");
        let out_f = out.join("f");
        let src_id = ItemIdentity::inspect(&alias_f).unwrap();
        std::fs::copy(&alias_f, &out_f).unwrap();
        let out_id = ItemIdentity::inspect(&out_f).unwrap();
        journal.push(Entry {
            op: "copy".into(),
            steps: vec![copied_as(&alias_f, &out_f, src_id, out_id)],
        });

        journal.undo().unwrap();
        journal.undo().unwrap();
        let _bump = root.file("bump", "b");

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "newfile",
            "alias inline newfile {mode:?}"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "alias inline copy {mode:?}"
        );
        assert!(out_f.exists());
    }

    // 700-file listed copy through alias (699 common-base alias/f* + 1 explicit trailing source other_alias/exp).
    const COUNT: usize = 700;
    for mode in MODES {
        let root = TestDir::new("undorebase-r4-alias-listed");
        let history = root.join("history");
        root.dir("seed");
        let dir_a = root.dir("A");
        let other = root.dir("other");
        let dst = root.dir("dst");
        let alias = root.join("alias");
        let other_alias = root.join("other_alias");
        symlink(&dir_a, &alias).unwrap();
        symlink(&other, &other_alias).unwrap();
        let seed_paths: Vec<String> = (0..COUNT)
            .map(|n| {
                root.file(&format!("seed/f{n:04}"), &format!("body-{n}"))
                    .to_string_lossy()
                    .into()
            })
            .collect();
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        journal.push(listed_copy(seed_paths, dir_a.clone(), history.clone()));
        let (exp_path, exp_id) = crate::backend::menu_actions::create_file(&other, "exp").unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: exp_path,
                identity: exp_id,
            }],
        });
        let mut alias_paths: Vec<String> = (0..COUNT - 1)
            .map(|n| alias.join(format!("f{n:04}")).to_string_lossy().into())
            .collect();
        alias_paths.push(other_alias.join("exp").to_string_lossy().into());
        journal.push(listed_copy(alias_paths, dst.clone(), history.clone()));

        journal.undo().unwrap();
        journal.undo().unwrap();
        journal.undo().unwrap();
        let _bump = root.file("bump", "z");

        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "alias list op1 {mode:?}"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "newfile",
            "alias list op2 {mode:?}"
        );
        assert_eq!(
            redo_with_mode(mode, &history, &mut journal),
            "copy",
            "alias list op3 {mode:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("f0000")).unwrap(),
            "body-0"
        );
        assert_eq!(
            std::fs::read_to_string(dst.join("f0698")).unwrap(),
            "body-698"
        );
        assert!(dst.join("exp").exists());
    }

    // Negative control: copying a symlink itself NEVER follows its final leaf component.
    let root = TestDir::new("undorebase-r4-no-follow-leaf");
    let dir_a = root.dir("A");
    let alias = root.join("alias");
    let target_sym = root.join("target_sym");
    let leaf_sym = dir_a.join("leaf_sym");
    symlink(&dir_a, &alias).unwrap();
    symlink(root.file("real", "r"), &target_sym).unwrap();
    symlink(&target_sym, &leaf_sym).unwrap();
    let (l40, l41) = (link_id(40), link_id(41));
    let make_redo = || {
        vec![Replay::from_steps(
            "copy".into(),
            vec![
                (
                    Step::Copied {
                        from: leaf_sym.clone(),
                        to: root.join("out1"),
                        source: l40.clone(),
                        created: link_id(90),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(l40.clone()),
                    None,
                    None,
                ),
                (
                    Step::Copied {
                        from: alias.join("leaf_sym"),
                        to: root.join("out2"),
                        source: l40.clone(),
                        created: link_id(91),
                        manifest: None,
                        manifest_nonce: None,
                        merge: false,
                        rename_fat: false,
                    },
                    Some(l40.clone()),
                    None,
                    None,
                ),
            ],
        )]
    };
    for mode in MODES {
        let steps = run_finishes(
            mode,
            make_redo(),
            &[(vec![], vec![(target_sym.clone(), l40.clone(), l41.clone())])],
        );
        assert_eq!(
            steps[0][0].1.as_ref(),
            Some(&l40),
            "{mode:?}: leaf_sym must not follow to target_sym"
        );
        assert_eq!(
            steps[0][1].1.as_ref(),
            Some(&l40),
            "{mode:?}: alias/leaf_sym must not follow final component"
        );
    }
}
