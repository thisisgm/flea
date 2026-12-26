use super::tests::{make_ops, push_job, s};
use super::*;
use crate::backend::actionmanifest::Manifest;
use crate::backend::actions::Action;
use crate::backend::jobs::State;
use crate::backend::jobwork::Work;
use crate::backend::menu_actions::Selected;
use crate::backend::opsdispatch::{do_mkdir, do_newfile, do_rename, do_undo, start_trash};
use crate::backend::testdir::TestDir;
use crate::backend::undo::ItemIdentity;
use std::os::unix::fs::symlink;

struct ForbidProbeGuard;
impl ForbidProbeGuard {
    fn set(prefix: PathBuf) -> Self {
        walk::set_forbid_probe(Some(prefix));
        Self
    }
}
impl Drop for ForbidProbeGuard {
    fn drop(&mut self) {
        walk::set_forbid_probe(None);
    }
}

fn action_work(paths: Vec<PathBuf>, script: bool, selection: Option<Vec<Selected>>) -> Work {
    Work::Action {
        action: Action {
            id: if script {
                "script:hold.sh"
            } else {
                "action:hold.toml"
            }
            .into(),
            script,
            manifest: Manifest {
                name: "Hold".into(),
                mime: vec!["*/*".into()],
                selection: "many".into(),
                mode: "background".into(),
                run: vec!["/bin/true".into()],
            },
        },
        paths: paths.into_iter().map(|p| s(&p)).collect(),
        selection,
    }
}

#[test]
fn custom_action_allows_unrelated_folder_and_refuses_action_folder() {
    let d = TestDir::new("opscope-action");
    let (work, sub, other) = (d.dir("work"), d.dir("work/sub"), d.dir("other"));
    let (sel, wsib, subfile, ofile) = (
        d.file("work/selected.txt", "s"),
        d.file("work/sibling.txt", "w"),
        d.file("work/sub/inner.txt", "i"),
        d.file("other/a.txt", "a"),
    );

    for (state, script) in [
        (State::Running, false),
        (State::Waiting, false),
        (State::Running, true),
    ] {
        let mut ops = make_ops();
        push_job(
            &mut ops,
            1,
            "action",
            state,
            Some(action_work(vec![sel.clone()], script, None)),
        );
        // Unrelated folders and non-colliding siblings in the parent of work stay allowed.
        assert!(!blocks_mkdir(&ops, &s(&other), "fresh", None));
        assert!(!blocks_newfile(&ops, &s(&other), "fresh.txt"));
        assert!(!blocks_rename(&ops, &s(&ofile), "b.txt"));
        assert!(!blocks_mkdir(&ops, &s(d.path()), "unrelated", None));
        // The action folder, its subfolders, and renaming or colliding with it stay refused.
        for dir in [&work, &sub] {
            assert!(blocks_mkdir(&ops, &s(dir), "fresh", None));
            assert!(blocks_newfile(&ops, &s(dir), "fresh.txt"));
        }
        assert!(blocks_rename(&ops, &s(&wsib), "other.txt"));
        assert!(blocks_rename(&ops, &s(&subfile), "other.txt"));
        assert!(blocks_rename(&ops, &s(&work), "work2"));
        assert!(blocks_mkdir(&ops, &s(d.path()), "WORK", None));
    }

    // End-to-end dispatch: mkdir/newfile/rename work in other; work, undo and trash stay refused; undo order holds.
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "action",
        State::Running,
        Some(action_work(vec![sel], false, None)),
    );
    let mut buf = Vec::new();
    do_mkdir(&mut buf, &mut ops, &s(&work), "blocked", None);
    assert!(String::from_utf8_lossy(&buf).contains("already running"));
    buf.clear();
    do_mkdir(&mut buf, &mut ops, &s(&other), "made_dir", None);
    assert!(String::from_utf8_lossy(&buf).contains(r#""t":"made","ok":true"#));
    buf.clear();
    do_newfile(&mut buf, &mut ops, &s(&other), "made.txt", 1);
    assert!(String::from_utf8_lossy(&buf).contains(r#""ok":true"#));
    buf.clear();
    crate::backend::renamework::test_request(&mut buf, &mut ops, |out, o| {
        do_rename(out, o, &s(&ofile), "b.txt")
    });
    assert!(String::from_utf8_lossy(&buf).contains(r#""t":"renamed","ok":true"#));
    buf.clear();
    do_undo(&mut buf, &mut ops);
    assert!(String::from_utf8_lossy(&buf).contains("already running"));
    buf.clear();
    start_trash(&mut buf, &mut ops, vec![s(&other.join("b.txt"))], 0, 2);
    assert!(String::from_utf8_lossy(&buf).contains("already running"));

    ops.jobs.rows[0].state = State::Done;
    for expect in ["rename", "newfile", "mkdir"] {
        buf.clear();
        do_undo(&mut buf, &mut ops);
        assert!(String::from_utf8_lossy(&buf).contains(&format!(r#""op":"{expect}""#)));
    }
    assert!(ofile.exists() && !other.join("made.txt").exists() && !other.join("made_dir").exists());
}

#[test]
fn custom_action_remote_batch_skips_remote_probes_and_resolves_parent_once() {
    let d = TestDir::new("opscope-action-remote");
    let (home, mnt, other) = (d.dir("home"), d.dir("mnt"), d.dir("other"));
    let rem_c = mnt.canonicalize().unwrap().join("sshfs");
    let home_nas = home.join("nas");
    symlink(&rem_c, &home_nas).unwrap();
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 0:99 / {} rw - fuse.sshfs host:/export rw\n",
        rem_c.display(),
    ));

    for base in [rem_c.join("dir"), home_nas.join("dir")] {
        let paths: Vec<PathBuf> = (0..200)
            .map(|i| base.join(format!("f{i:03}.txt")))
            .collect();
        let mut ops = make_ops();
        push_job(
            &mut ops,
            1,
            "action",
            State::Running,
            Some(action_work(paths, false, None)),
        );
        let _guard = ForbidProbeGuard::set(rem_c.clone());
        walk::RESOLVE_CALLS.with(|c| c.set(0));
        assert!(!blocks_in(
            &ops,
            (&other, None, Some("local_new"), None),
            &table
        ));
        assert!(walk::RESOLVE_CALLS.with(|c| c.get()) <= 2);
        assert!(blocks_in(
            &ops,
            (&rem_c.join("elsewhere"), None, Some("x"), None),
            &table
        ));
    }
    // Renaming the symlink or its local parent leading to the remote action stays refused.
    let mut ops = make_ops();
    let paths = vec![home_nas.join("dir/a.txt")];
    push_job(
        &mut ops,
        2,
        "action",
        State::Running,
        Some(action_work(paths, false, None)),
    );
    let _guard = ForbidProbeGuard::set(rem_c);
    assert!(blocks_in(
        &ops,
        (&home, Some(&home_nas), Some("nas2"), None),
        &table
    ));
    assert!(blocks_in(
        &ops,
        (home.parent().unwrap(), Some(&home), Some("home2"), None),
        &table
    ));
}

#[test]
fn custom_action_edge_cases_fail_closed_and_cover_multi_folder_and_retry() {
    let d = TestDir::new("opscope-action-edges");
    let (a, b, other) = (d.dir("a"), d.dir("b"), d.dir("other"));
    let (fa, fb) = (d.file("a/one.txt", "1"), d.file("b/two.txt", "2"));

    for bad in [vec![], vec![PathBuf::from("/")]] {
        let mut ops = make_ops();
        push_job(
            &mut ops,
            1,
            "action",
            State::Running,
            Some(action_work(bad, false, None)),
        );
        assert!(blocks_mkdir(&ops, &s(&other), "x", None));
    }

    let mut multi = make_ops();
    push_job(
        &mut multi,
        2,
        "action",
        State::Running,
        Some(action_work(vec![fa.clone(), fb.clone()], false, None)),
    );
    assert!(blocks_mkdir(&multi, &s(&a), "x", None));
    assert!(blocks_mkdir(&multi, &s(&b), "x", None));
    assert!(!blocks_mkdir(&multi, &s(&other), "x", None));

    let id = ItemIdentity::inspect(&fb).unwrap();
    let mut retried = make_ops();
    push_job(
        &mut retried,
        3,
        "action",
        State::Running,
        Some(action_work(
            vec![fa],
            false,
            Some(vec![Selected::retry_item(fb, id)]),
        )),
    );
    assert!(blocks_mkdir(&retried, &s(&a), "x", None));
    assert!(blocks_mkdir(&retried, &s(&b), "x", None));
    assert!(!blocks_mkdir(&retried, &s(&other), "x", None));
}

fn action_on(paths: Vec<PathBuf>) -> Ops {
    let mut ops = make_ops();
    let work = action_work(paths, false, None);
    push_job(&mut ops, 1, "action", State::Running, Some(work));
    ops
}

#[test]
fn custom_action_protects_what_a_selected_link_leads_to() {
    let d = TestDir::new("opscope-action-links");
    let (work, hop, other, far) = (d.dir("work"), d.dir("hop"), d.dir("other"), d.dir("far"));
    let (real_dir, sub) = (d.dir("other/real_dir"), d.dir("other/real_dir/sub"));
    let (real, inner) = (d.file("other/real.txt", "r"), d.file("other/real_dir/in.txt", "i"));
    let ffile = d.file("far/a.txt", "a");
    for (at, to) in [
        ("work/link_file", real.as_path()),
        ("work/link_dir", Path::new("../other/real_dir")),
        ("work/link_gone", Path::new("../other/gone.txt")),
        ("hop/z2_file", Path::new("../other/real.txt")),
        ("hop/z2_dir", real_dir.as_path()),
        ("work/z1_file", Path::new("../hop/z2_file")),
        ("work/z1_dir", Path::new("../hop/z2_dir")),
    ] {
        symlink(to, d.join(at)).unwrap();
    }

    for (link, end, middle) in [
        ("link_file", &real, None),
        ("link_dir", &real_dir, None),
        ("z1_file", &real, Some("z2_file")),
        ("z1_dir", &real_dir, Some("z2_dir")),
    ] {
        let ops = action_on(vec![work.join(link)]);
        // The target, its folder and every link on the way keep their names.
        assert!(blocks_rename(&ops, &s(end), "moved"), "{link}: target");
        assert!(blocks_rename(&ops, &s(&other), "other2"), "{link}: target folder");
        let leaf = end.file_name().unwrap().to_str().unwrap();
        assert!(blocks_mkdir(&ops, &s(&other), leaf, None), "{link}: same name");
        assert!(blocks_newfile(&ops, &s(&other), leaf), "{link}: same name");
        if let Some(z2) = middle {
            assert!(blocks_rename(&ops, &s(&hop.join(z2)), "z3"), "{link}: middle link");
            assert!(blocks_rename(&ops, &s(&hop), "hop2"), "{link}: middle folder");
        }
        // A linked folder is worked in, so everything below it is refused too.
        let in_dir = end == &real_dir;
        for dir in [&real_dir, &sub] {
            assert_eq!(blocks_mkdir(&ops, &s(dir), "fresh", None), in_dir, "{link}");
            assert_eq!(blocks_newfile(&ops, &s(dir), "fresh.txt"), in_dir, "{link}");
        }
        assert_eq!(blocks_rename(&ops, &s(&inner), "in2.txt"), in_dir, "{link}");
        // Unrelated folders and other names beside the target or a middle link stay allowed.
        for dir in [&far, &hop, &other] {
            assert!(!blocks_mkdir(&ops, &s(dir), "fresh", None), "{link}");
            assert!(!blocks_newfile(&ops, &s(dir), "fresh.txt"), "{link}");
        }
        assert!(!blocks_rename(&ops, &s(&ffile), "b.txt"), "{link}");
    }

    // A command can create the missing target of a dangling link.
    let ops = action_on(vec![work.join("link_gone")]);
    assert!(blocks_newfile(&ops, &s(&other), "gone.txt"));
    assert!(!blocks_newfile(&ops, &s(&other), "fresh.txt"));
}

#[test]
fn custom_action_link_into_a_server_is_protected_without_reading_the_server() {
    let d = TestDir::new("opscope-action-link-remote");
    let (work, hop, other) = (d.dir("work"), d.dir("hop"), d.dir("other"));
    let (mnt, twin) = (d.dir("mnt").canonicalize().unwrap(), d.dir("twin").canonicalize().unwrap());
    let (nas, nas_twin) = (mnt.join("nas"), twin.join("nas"));
    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 0:98 / {} rw - fuse.sshfs host:/export rw\n\
         3 1 0:99 / {} rw - fuse.sshfs host:/export rw\n",
        nas.display(),
        nas_twin.display(),
    ));
    symlink(nas.join("dir/a.txt"), work.join("direct")).unwrap();
    symlink(&nas, work.join("root")).unwrap();
    symlink(nas.join("dir"), hop.join("z2")).unwrap();
    symlink(Path::new("../hop/z2"), work.join("chain")).unwrap();

    let _guard = ForbidProbeGuard::set(nas.clone());
    for item in [work.join("direct"), work.join("root"), work.join("chain"), nas.clone()] {
        let ops = action_on(vec![item.clone()]);
        assert!(blocks_in(&ops, (&nas.join("dir"), None, Some("x"), None), &table));
        assert!(blocks_in(&ops, (&mnt, Some(&nas), Some("nas2"), None), &table));
        assert!(!blocks_in(&ops, (&other, None, Some("fresh"), None), &table));
        if item != nas {
            // The same export mounted twice is the same server folder.
            assert!(blocks_in(&ops, (&nas_twin, None, Some("x"), None), &table));
        }
    }
    let ops = action_on(vec![work.join("chain")]);
    let z2 = hop.join("z2");
    assert!(blocks_in(&ops, (&hop, Some(&z2), Some("z3"), None), &table));
}

#[test]
fn custom_action_link_that_cannot_be_followed_refuses_everything() {
    let d = TestDir::new("opscope-action-link-autofs");
    let (work, hop, other) = (d.dir("work"), d.dir("hop"), d.dir("other"));
    let auto = d.dir("auto").canonicalize().unwrap();
    symlink(auto.join("a.txt"), work.join("direct")).unwrap();
    symlink(auto.join("a.txt"), hop.join("z2")).unwrap();
    symlink(Path::new("../hop/z2"), work.join("chain")).unwrap();
    symlink(Path::new("loop"), work.join("loop")).unwrap();
    let root = "1 0 8:1 / / rw - ext4 /dev/vda rw\n";
    let plain = MountTable::parse(root);
    let table = MountTable::parse(&format!(
        "{root}2 1 0:99 / {} rw - autofs systemd-1 rw\n",
        auto.display()
    ));
    let req = (other.as_path(), None, Some("fresh"), None);
    for link in ["direct", "chain"] {
        let ops = action_on(vec![work.join(link)]);
        assert!(blocks_in(&ops, req, &table), "{link}");
        assert!(!blocks_in(&ops, req, &plain), "{link}");
    }
    assert!(blocks_in(&action_on(vec![work.join("loop")]), req, &plain));
}
