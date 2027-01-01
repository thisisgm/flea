// Regression tests for LinkKind::Relative target text preserving an unfollowed leaf when the
// recorded source ends with `/` or `/.`, verified across local, shared-fast, and shared-fallback
// journals when the relative link is copied to a sibling tree before redo.
use super::*;
use crate::backend::link::LinkKind;
use crate::backend::menu_actions::create_file;
use crate::backend::opsdispatch::run_link;
use std::os::unix::ffi::OsStrExt;

fn pending_oldest_redo_steps(
    mode: Mode,
    history: &Path,
    journal: &Journal,
) -> Vec<(Step, Option<ItemIdentity>)> {
    let raw = if matches!(mode, Mode::Local) {
        journal.test_redo_steps(0).unwrap()
    } else {
        let after = decode(&std::fs::read_to_string(history.join(JOURNAL_FILE)).unwrap()).unwrap();
        let StoredRedo::Ok(r) = &after.redo[0] else {
            panic!("expected ok replay at redo[0]");
        };
        r.steps_data().1
    };
    raw.into_iter()
        .map(|(step, input, _, _)| (step, input))
        .collect()
}

fn verify_relocated_relative_link_redo(tag: &str, suffix: Option<&str>, want_suffix: &[u8]) {
    for mode in MODES {
        let root = TestDir::new(tag);
        let history = root.join("history");
        let mut journal = Journal::new();
        if !matches!(mode, Mode::Local) {
            journal.attach_test_shared(history.clone());
        }

        let dir_a = root.dir("A");
        let dir_d = root.dir("d");
        let other_d = root.dir("other/d");
        let other_alias = root.dir("other/alias");
        let out = root.dir("out");
        assert!(!root.join("other/A").exists());
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        // Op 1: create /r/other/alias/f and hold an open read fd to prevent inode reuse.
        let (file_f, f0) = create_file(&other_alias, "f").unwrap();
        let _keep_ino = File::open(&file_f).unwrap();
        journal.push(Entry {
            op: "newfile".into(),
            steps: vec![Step::MadeFile {
                path: file_f.clone(),
                identity: f0.clone(),
            }],
        });

        // Op 2: paste a LinkKind::Relative link from /r/alias/, /r/alias/., or /r/alias into /r/d.
        let link_src = match suffix {
            Some(s) => alias.join(s),
            None => alias.clone(),
        };
        if !want_suffix.is_empty() {
            assert!(link_src.as_os_str().as_bytes().ends_with(want_suffix));
        }
        let linked = run_link(
            "relative",
            vec![link_src.to_string_lossy().into_owned()],
            dir_d.clone(),
            Policy::default(),
        );
        assert_eq!(
            (linked.ok, linked.failed, linked.skipped),
            (1, 0, 0),
            "{mode:?}: {}",
            linked.first_err
        );
        assert_eq!(linked.steps.len(), 1);
        let Step::Linked {
            path: link_in_d,
            source: rec_src,
            kind,
            ..
        } = &linked.steps[0]
        else {
            panic!("expected Step::Linked, got {:?}", linked.steps[0]);
        };
        assert_eq!(*kind, LinkKind::Relative);
        assert_eq!(*rec_src, link_src);
        assert_eq!(*link_in_d, dir_d.join("alias"));
        assert_eq!(
            std::fs::read_link(link_in_d).unwrap(),
            Path::new("../alias"),
            "{mode:?}: initial relative link text before copy"
        );
        let link_in_d = link_in_d.clone();
        journal.push(Entry {
            op: "link".into(),
            steps: linked.steps,
        });

        // Op 3: copy the plain link /r/d/alias into /r/other/d.
        let copy_link = listed_copy(
            vec![link_in_d.to_string_lossy().into_owned()],
            other_d.clone(),
            history.clone(),
        );
        assert_eq!(copy_link.steps.len(), 1);
        let copied_link = other_d.join("alias");
        assert_eq!(
            std::fs::read_link(&copied_link).unwrap(),
            Path::new("../alias"),
            "{mode:?}: copied relative link text before undo"
        );
        journal.push(copy_link);

        // Op 4: copy /r/other/d/alias/f (resolving to /r/other/alias/f) into /r/out.
        let via_relocated = copied_link.join("f");
        let copy_file = listed_copy(
            vec![via_relocated.to_string_lossy().into_owned()],
            out.clone(),
            history.clone(),
        );
        assert_eq!(copy_file.steps.len(), 1);
        let Step::Copied {
            from: rec_from,
            to: out_f,
            source: rec_f0,
            ..
        } = &copy_file.steps[0]
        else {
            panic!("expected Step::Copied, got {:?}", copy_file.steps[0]);
        };
        assert_eq!(*rec_from, via_relocated);
        assert_eq!(*rec_f0, f0);
        let out_f = out_f.clone();
        journal.push(copy_file);

        // Undo all 4 operations.
        for _ in 0..4 {
            journal.undo().unwrap();
        }
        assert!(
            !file_f.exists()
                && link_in_d.symlink_metadata().is_err()
                && copied_link.symlink_metadata().is_err()
                && !out_f.exists(),
            "{mode:?}: all 4 operations must be undone"
        );

        // Redo Op 1 (recreate f with a distinct inode).
        assert_eq!(redo_with_mode(mode, &history, &mut journal), "newfile");
        let f1 = ItemIdentity::inspect(&file_f).unwrap();
        assert_ne!(f1, f0, "{mode:?}: open read fd must prevent inode reuse");

        // Both saved identity fields (input and source) on the pending final copy must be rebased to f1.
        let pending = pending_oldest_redo_steps(mode, &history, &journal);
        assert_eq!(
            pending.len(),
            1,
            "{mode:?}: expected single step on final copy"
        );
        let (
            Step::Copied {
                source: rebased_source,
                ..
            },
            rebased_input,
        ) = &pending[0]
        else {
            panic!(
                "{mode:?}: expected pending Step::Copied, got {:?}",
                pending[0]
            );
        };
        assert_eq!(
            rebased_input.as_ref(),
            Some(&f1),
            "{mode:?}: pending final copy saved input must be rebased to recreated f"
        );
        assert_eq!(
            *rebased_source, f1,
            "{mode:?}: pending final copy saved source must be rebased to recreated f"
        );

        // Redo Op 2 (link), Op 3 (copy link), and Op 4 (copy f via relocated link).
        assert_eq!(redo_with_mode(mode, &history, &mut journal), "link");
        assert_eq!(
            std::fs::read_link(&link_in_d).unwrap(),
            Path::new("../alias"),
            "{mode:?}: redone relative link text before copy"
        );
        assert_eq!(redo_with_mode(mode, &history, &mut journal), "copy");
        assert_eq!(
            std::fs::read_link(&copied_link).unwrap(),
            Path::new("../alias"),
            "{mode:?}: redone copied relative link text"
        );
        assert_eq!(redo_with_mode(mode, &history, &mut journal), "copy");
        assert!(out_f.is_file(), "{mode:?}: final copy must create /r/out/f");
    }
}

#[test]
fn r14_relative_link_from_trailing_slash_symlink_relocated_rebases_on_redo() {
    verify_relocated_relative_link_redo("undorebase-r14-rel-slash", Some(""), b"/");
}

#[test]
fn r14_relative_link_from_trailing_dot_symlink_relocated_rebases_on_redo() {
    verify_relocated_relative_link_redo("undorebase-r14-rel-dot", Some("."), b"/.");
}

#[test]
fn r14_relative_link_from_plain_symlink_relocated_control_rebases_on_redo() {
    verify_relocated_relative_link_redo("undorebase-r14-rel-plain", None, b"");
}
