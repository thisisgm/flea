// Split test submodule kept under the 400-line file budget after rustfmt.
use super::*;

// Pending copy lists in BOTH SharedFast and SharedFallback must open and validate list files strictly outside
// undosharelock, issuing ZERO pathname lstat or read_link calls during the flock interval for both recreated
// and move-only redos.
#[test]
fn r6_pending_list_zero_locked_lstat_and_read_link_in_both_shared_modes() {
    for fallback in [false, true] {
        // Case 1: Recreated file + symlinked source dir + 600-file pending copy list.
        let root = TestDir::new("undorebase-r6-list-lockfree");
        let history = root.join("history");
        let dir_a = root.dir("A");
        let dst = root.dir("dst");
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();
        let mut journal = Journal::new();
        journal.attach_test_shared(history.clone());

        let (file_a, made_id) = crate::backend::menu_actions::create_file(&dir_a, "f0000").unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_a.clone(),
                identity: made_id,
            }],
        });
        let mut paths = vec![alias.join("f0000").to_string_lossy().into_owned()];
        for n in 1..600 {
            root.file(&format!("A/f{n:04}"), "v");
            paths.push(
                alias
                    .join(format!("f{n:04}"))
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        journal.push(listed_copy(paths, dst.clone(), history.clone()));

        journal.undo().unwrap();
        journal.undo().unwrap();
        let _bump = root.file("bump", "z");

        let shared = Shared::at(history.clone()).unwrap();
        let (tx, _rx) = channel();
        let StoredRedo::Ok(replay) = claim_redo(&shared).unwrap().unwrap() else {
            panic!()
        };
        let Ran {
            mut entry,
            changes,
            recreated,
            hardlinks,
            result,
            mut records,
            ..
        } = replay.run(1, &AtomicBool::new(false), &tx);
        records.persist(Some(&history), &mut entry.steps);
        assert_eq!(result.unwrap(), "newfile");
        if fallback {
            dirty_journal(&history);
        }

        undoprobe::reset();
        finish_redone(&shared, entry, &changes, &recreated, &hardlinks, false).unwrap();
        let counts = undoprobe::snapshot();
        assert_eq!(
            counts.locked_read_links, 0,
            "recreated fallback={fallback}: zero read_link under undosharelock"
        );
        assert_eq!(
            counts.locked_disk_lstats, 0,
            "recreated fallback={fallback}: zero disk lstat under undosharelock"
        );
        assert_eq!(
            counts.locked_list_lstats, 0,
            "recreated fallback={fallback}: zero list pathname lstat under undosharelock"
        );
        assert!(
            counts.list_lstats > 0,
            "recreated fallback={fallback}: list was pre-opened and checked outside lock"
        );
        assert!(
            counts.disk_read_links > 0,
            "recreated fallback={fallback}: alias symlink was probed outside lock"
        );
        assert_eq!(
            counts.decodes,
            if fallback { 2 } else { 1 },
            "recreated fallback={fallback}: exact decode count"
        );

        // The pending 600-file listed copy must now succeed cleanly with its rebased source identity.
        let StoredRedo::Ok(replay2) = claim_redo(&shared).unwrap().unwrap() else {
            panic!()
        };
        let ran2 = replay2.run(2, &AtomicBool::new(false), &tx);
        assert_eq!(ran2.result.unwrap(), "copy");
        assert!(dst.join("f0000").exists());
        assert!(dst.join("f0599").exists());

        // Case 2: Move-only redo (recreated empty, changes non-empty) with a pending 600-file copy list.
        let root2 = TestDir::new("undorebase-r6-list-move-lockfree");
        let history2 = root2.join("history");
        let src2 = root2.dir("src");
        let moved_dir = root2.dir("moved");
        let dst2 = root2.dir("dst");
        let f_orig = root2.file("src/orig", "mv");
        let f_moved = moved_dir.join("f0000");
        let mut journal2 = Journal::new();
        journal2.attach_test_shared(history2.clone());

        let before = ItemIdentity::inspect(&f_orig).unwrap();
        std::fs::rename(&f_orig, &f_moved).unwrap();
        let after = ItemIdentity::inspect(&f_moved).unwrap();
        journal2.push(Entry {
            op: "move".into(),
            steps: vec![Step::Moved {
                from: f_orig.clone(),
                to: f_moved.clone(),
                before,
                after,
                rename_fat: false,
            }],
        });
        let mut paths2 = vec![f_moved.to_string_lossy().into_owned()];
        for n in 1..600 {
            paths2.push(
                root2
                    .file(&format!("moved/f{n:04}"), "x")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        journal2.push(listed_copy(paths2, dst2.clone(), history2.clone()));

        journal2.undo().unwrap();
        journal2.undo().unwrap();
        let shared2 = Shared::at(history2.clone()).unwrap();
        let StoredRedo::Ok(m_replay) = claim_redo(&shared2).unwrap().unwrap() else {
            panic!()
        };
        let Ran {
            mut entry,
            changes,
            recreated,
            hardlinks,
            result,
            mut records,
            ..
        } = m_replay.run(3, &AtomicBool::new(false), &tx);
        records.persist(Some(&history2), &mut entry.steps);
        assert_eq!(result.unwrap(), "move");
        assert!(recreated.is_empty() && !changes.is_empty());
        if fallback {
            dirty_journal(&history2);
        }

        undoprobe::reset();
        finish_redone(&shared2, entry, &changes, &recreated, &hardlinks, false).unwrap();
        let mcounts = undoprobe::snapshot();
        assert_eq!(
            mcounts.locked_read_links, 0,
            "move-only fallback={fallback}: zero read_link under lock"
        );
        assert_eq!(
            mcounts.locked_disk_lstats, 0,
            "move-only fallback={fallback}: zero disk lstat under lock"
        );
        assert_eq!(
            mcounts.locked_list_lstats, 0,
            "move-only fallback={fallback}: zero list pathname lstat under lock"
        );
        assert!(
            mcounts.list_lstats > 0,
            "move-only fallback={fallback}: known lists pre-opened outside lock"
        );
        assert_eq!(mcounts.decodes, if fallback { 2 } else { 1 });

        let StoredRedo::Ok(m_replay2) = claim_redo(&shared2).unwrap().unwrap() else {
            panic!()
        };
        let mran2 = m_replay2.run(4, &AtomicBool::new(false), &tx);
        assert_eq!(mran2.result.unwrap(), "copy");
        assert_eq!(std::fs::read_to_string(dst2.join("f0000")).unwrap(), "mv");
        let _ = src2;
    }
}
