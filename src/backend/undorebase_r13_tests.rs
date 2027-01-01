// Regression tests for trailing `/` and `/.` final-symlink resolution on copy redo rebasing
// across local, shared-fast, and shared-fallback journals, plus plain-symlink contrast cases.
use super::*;
use std::os::unix::ffi::OsStrExt;

type RawStep = (
    Step,
    Option<ItemIdentity>,
    Option<(PathBuf, ItemIdentity)>,
    Option<ItemIdentity>,
);

fn make_dir_id(ino: u64) -> ItemIdentity {
    ItemIdentity::from_parts(
        7,
        ino,
        0o040000,
        4096,
        (1_700_000_000, 0),
        (1_700_000_000, 0),
        Some((1_700_000_000, 0)),
    )
}

fn cp_step(from: &Path, to: &Path, src: &ItemIdentity, dst: ItemIdentity) -> RawStep {
    (
        copied_as(from, to, src.clone(), dst),
        Some(src.clone()),
        None,
        None,
    )
}

struct DirAliasFixture {
    _root: TestDir,
    history: PathBuf,
    dst: PathBuf,
    journal: Journal,
    dir_a: PathBuf,
    a0: ItemIdentity,
    _keep_ino: File,
    alias: PathBuf,
}

fn setup_dir_alias(tag: &str, mode: Mode) -> DirAliasFixture {
    let root = TestDir::new(tag);
    let history = root.join("history");
    let dst = root.dir("dst");
    let mut journal = Journal::new();
    if !matches!(mode, Mode::Local) {
        journal.attach_test_shared(history.clone());
    }
    let dir_a = root.dir("A");
    let a0 = ItemIdentity::inspect(&dir_a).unwrap();
    let keep_ino = File::open(&dir_a).unwrap();
    let alias = root.join("alias");
    symlink(&dir_a, &alias).unwrap();
    journal.push(Entry {
        op: "newfolder".into(),
        steps: vec![Step::MadeDir {
            path: dir_a.clone(),
            identity: a0.clone(),
        }],
    });
    DirAliasFixture {
        _root: root,
        history,
        dst,
        journal,
        dir_a,
        a0,
        _keep_ino: keep_ino,
        alias,
    }
}

fn push_dir_copy(
    f: &mut DirAliasFixture,
    from: &Path,
    subdir: &str,
    want_suffix: &[u8],
) -> PathBuf {
    let parent = f.dst.join(subdir);
    std::fs::create_dir(&parent).unwrap();
    let entry = listed_copy(
        vec![from.to_string_lossy().into_owned()],
        parent,
        f.history.clone(),
    );
    assert_eq!(entry.steps.len(), 1);
    let Step::Copied {
        from: rec_from,
        to: rec_to,
        source,
        ..
    } = &entry.steps[0]
    else {
        panic!("expected Step::Copied, got {:?}", entry.steps[0]);
    };
    assert!(rec_from.as_os_str().as_bytes().ends_with(want_suffix));
    assert_eq!(*source, f.a0);
    assert!(source.is_dir());
    let out = rec_to.clone();
    f.journal.push(entry);
    out
}

fn run_replay_rebase(
    mode: Mode,
    root: &TestDir,
    replay: Replay,
    recreated_path: &Path,
    old_id: &ItemIdentity,
    new_id: &ItemIdentity,
) -> Vec<RawStep> {
    if matches!(mode, Mode::Local) {
        let mut journal = Journal::new();
        journal.test_push_redo(replay);
        journal.test_rebase_redone(
            &[],
            &[(recreated_path.to_path_buf(), old_id.clone(), new_id.clone())],
        );
        return journal.test_redo_steps(0).unwrap();
    }
    let runtime = root.join("runtime");
    let shared = Shared::at(runtime.clone()).unwrap();
    let doc = Doc {
        undo: vec![],
        redo: vec![StoredRedo::Ok(replay)],
        push_gen: 1,
        job_gen: 1,
    };
    std::fs::write(runtime.join(JOURNAL_FILE), render(&encode(&doc))).unwrap();
    if matches!(mode, Mode::SharedFallback) {
        dirty_journal(&runtime);
    }
    finish_redone(
        &shared,
        Entry {
            op: "noop".into(),
            steps: vec![],
        },
        &[],
        &[(
            CompactPath::from_path(recreated_path),
            old_id.clone(),
            new_id.clone(),
        )],
        &[],
        false,
    )
    .unwrap();
    let after = decode(&std::fs::read_to_string(runtime.join(JOURNAL_FILE)).unwrap()).unwrap();
    let StoredRedo::Ok(r) = &after.redo[0] else {
        panic!("expected ok replay")
    };
    r.steps_data().1
}

// Recreating /r/A behind symlink alias -> /r/A must rebase pending copies made through BOTH
// /r/A/ and /r/alias/ across local, shared-fast, and shared-fallback journals so both redos pass.
#[test]
fn r13_trailing_slash_symlink_and_dir_copy_rebase_on_redo() {
    for mode in MODES {
        let mut f = setup_dir_alias("undorebase-r13-trailing-slash", mode);
        let dir_slash = f.dir_a.join("");
        let alias_slash = f.alias.join("");
        let dst_dir = push_dir_copy(&mut f, &dir_slash, "from_dir", b"/");
        let dst_alias = push_dir_copy(&mut f, &alias_slash, "from_alias", b"/");

        for _ in 0..3 {
            f.journal.undo().unwrap();
        }
        assert!(!f.dir_a.exists() && !dst_dir.exists() && !dst_alias.exists());
        assert!(f.alias.symlink_metadata().is_ok());

        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "newfolder"
        );
        assert_ne!(ItemIdentity::inspect(&f.dir_a).unwrap(), f.a0);
        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "copy",
            "copy via /r/A/ {mode:?}"
        );
        assert!(dst_dir.is_dir());
        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "copy",
            "copy via /r/alias/ {mode:?}"
        );
        assert!(dst_alias.is_dir());
    }
}

// Trailing `/.` (/r/alias/.) also follows alias -> /r/A and rebases cleanly on redo.
#[test]
fn r13_trailing_dot_symlink_copy_rebases_on_redo() {
    for mode in MODES {
        let mut f = setup_dir_alias("undorebase-r13-trailing-dot", mode);
        let alias_dot = f.alias.join(".");
        let dst_dot = push_dir_copy(&mut f, &alias_dot, "from_dot", b"/.");

        f.journal.undo().unwrap();
        f.journal.undo().unwrap();
        assert!(!f.dir_a.exists() && !dst_dot.exists());

        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "newfolder"
        );
        assert_ne!(ItemIdentity::inspect(&f.dir_a).unwrap(), f.a0);
        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "copy",
            "copy via /r/alias/. {mode:?}"
        );
        assert!(dst_dot.is_dir());
    }
}

// Contrast case: plain /r/alias (no trailing `/`) copies the symlink itself and is NEVER falsely
// rebased by recreating /r/A, while /r/alias/ and /r/alias/. in the same replay do rebase.
#[test]
fn r13_plain_symlink_without_trailing_slash_not_falsely_rebased() {
    for mode in MODES {
        let mut f = setup_dir_alias("undorebase-r13-plain-symlink-e2e", mode);
        let link_id = ItemIdentity::inspect(&f.alias).unwrap();
        assert!(link_id.is_symlink());
        let dst_link = f.dst.join("alias");
        symlink(&f.dir_a, &dst_link).unwrap();
        let dst_link_id = ItemIdentity::inspect(&dst_link).unwrap();
        f.journal.push(Entry {
            op: "copy".into(),
            steps: vec![copied_as(&f.alias, &dst_link, link_id, dst_link_id)],
        });

        f.journal.undo().unwrap();
        f.journal.undo().unwrap();
        assert!(!f.dir_a.exists() && dst_link.symlink_metadata().is_err());

        assert_eq!(
            redo_with_mode(mode, &f.history, &mut f.journal),
            "newfolder"
        );
        assert_ne!(ItemIdentity::inspect(&f.dir_a).unwrap(), f.a0);
        assert_eq!(redo_with_mode(mode, &f.history, &mut f.journal), "copy");
        assert!(dst_link
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_link(&dst_link).unwrap(), f.dir_a);

        let root2 = TestDir::new("undorebase-r13-plain-symlink-id");
        let dir_a2 = root2.dir("A");
        let dst2 = root2.dir("dst");
        let alias2 = root2.join("alias");
        symlink(&dir_a2, &alias2).unwrap();
        let (old_id, new_id) = (make_dir_id(400), make_dir_id(500));
        let replay = Replay::from_steps(
            "copy".into(),
            vec![
                cp_step(&alias2, &dst2.join("plain"), &old_id, make_dir_id(601)),
                cp_step(
                    &alias2.join(""),
                    &dst2.join("slash"),
                    &old_id,
                    make_dir_id(602),
                ),
                cp_step(
                    &alias2.join("."),
                    &dst2.join("dot"),
                    &old_id,
                    make_dir_id(603),
                ),
            ],
        );

        let steps = run_replay_rebase(mode, &root2, replay, &dir_a2, &old_id, &new_id);
        assert_eq!(steps[0].1.as_ref(), Some(&old_id), "{mode:?}: plain alias");
        assert_eq!(steps[1].1.as_ref(), Some(&new_id), "{mode:?}: alias/");
        assert_eq!(steps[2].1.as_ref(), Some(&new_id), "{mode:?}: alias/.");
    }
}

// Trailing-slash copy propagates the target directory's subtree symlinks into the destination
// AND explicit trailing-slash sources in copy-list manifests rebase to the resolved target.
#[test]
fn r13_trailing_slash_copy_propagates_subtree_and_listed_explicit_from() {
    for mode in MODES {
        let root = TestDir::new("undorebase-r13-subtree");
        let dir_a = root.dir("A");
        let real = root.dir("real");
        let target = root.file("real/target", "v");
        let dst = root.dir("dst");
        symlink(&real, dir_a.join("sub")).unwrap();
        let alias = root.join("alias");
        symlink(&dir_a, &alias).unwrap();

        let (old_id, new_id) = (make_id(700), make_id(800));
        let copied_dir = root.join("copied");
        let replay = Replay::from_steps(
            "copy".into(),
            vec![
                cp_step(
                    &alias.join(""),
                    &copied_dir,
                    &make_dir_id(701),
                    make_dir_id(702),
                ),
                cp_step(
                    &copied_dir.join("sub/target"),
                    &dst.join("out"),
                    &old_id,
                    make_id(703),
                ),
            ],
        );
        let steps = run_replay_rebase(mode, &root, replay, &target, &old_id, &new_id);
        assert_eq!(steps[1].1.as_ref(), Some(&new_id), "{mode:?}: subtree copy");

        let root2 = TestDir::new("undorebase-r13-listed-explicit");
        let history = root2.join("runtime");
        let dir_a2 = root2.dir("A");
        let other = root2.dir("other");
        let dst2 = root2.dir("dst");
        let alias2 = root2.join("alias");
        symlink(&dir_a2, &alias2).unwrap();

        let (old_a, new_a) = (make_dir_id(900), make_dir_id(901));
        let mut raw_steps = Vec::with_capacity(list::AT_LEAST + 3);
        for n in 0..list::AT_LEAST {
            raw_steps.push(copied_as(
                &other.join(format!("f{n:04}")),
                &dst2.join(format!("f{n:04}")),
                make_id(1000 + n as u64),
                make_id(2000 + n as u64),
            ));
        }
        for (src, name, ino) in [
            (alias2.clone(), "plain", 3001),
            (alias2.join(""), "slash", 3002),
            (alias2.join("."), "dot", 3003),
        ] {
            raw_steps.push(copied_as(
                &src,
                &dst2.join(name),
                old_a.clone(),
                make_dir_id(ino),
            ));
        }
        list::Run::new(Some(history), &dst2, 0).finish(&mut raw_steps);
        assert_eq!(raw_steps.len(), 1);
        assert!(list::is_list(&raw_steps[0]));
        struct Unpark(Vec<u64>);
        impl Drop for Unpark {
            fn drop(&mut self) {
                list::unpark(&self.0);
            }
        }
        let _unpark = Unpark(list::nonces(&raw_steps));

        let replay2 = Replay::from_steps(
            "copy".into(),
            vec![(raw_steps[0].clone(), None, None, None)],
        );
        let _ = run_replay_rebase(mode, &root2, replay2, &dir_a2, &old_a, &new_a);

        let mut reader = list::List::open(&raw_steps[0]).unwrap();
        let mut records = Vec::new();
        while let Some(step) = reader.next().unwrap() {
            records.push(step);
        }
        let tail = &records[list::AT_LEAST..];
        let src_of = |step: &Step| match step {
            Step::Copied { source, .. } => source.clone(),
            other => panic!("expected Copied, got {other:?}"),
        };
        assert_eq!(src_of(&tail[0]), old_a, "{mode:?}: listed plain alias");
        assert_eq!(src_of(&tail[1]), new_a, "{mode:?}: listed alias/");
        assert_eq!(src_of(&tail[2]), new_a, "{mode:?}: listed alias/.");
    }
}
