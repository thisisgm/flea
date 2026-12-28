use super::*;
use crate::backend::archive::Formats;
use crate::backend::collide::Ask;
use crate::backend::jobs::{Job, State};
use crate::backend::jobwork::Work;
use crate::backend::opsdispatch::{do_mkdir, do_permissions_batch, do_undo, Ops};
use crate::backend::testdir::TestDir;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Instant;

pub(super) fn make_ops() -> Ops {
    Ops::new(channel().0)
}

pub(super) fn push_job(ops: &mut Ops, id: usize, kind: &str, state: State, work: Option<Work>) {
    ops.jobs.rows.push(Job {
        id,
        order: id,
        kind: kind.into(),
        provider: "",
        label: String::new(),
        phase: String::new(),
        check: String::new(),
        receipt: String::new(),
        target: String::new(),
        state,
        file: String::new(),
        done: 0,
        total: 1,
        bytes: 0,
        total_bytes: 0,
        item_bytes: 0,
        rate: 0,
        left: None,
        reason: String::new(),
        output: Vec::new(),
        undo: false,
        undo_key: None,
        cancelled: false,
        failed: Vec::new(),
        work,
        work_dir: Default::default(),
        proof: Proof::fixture(),
        cancel: Arc::new(AtomicBool::new(false)),
        drive: None,
        prepared: true,
        started: Instant::now(),
        reported: Instant::now(),
        moved: 0,
        index: None,
    });
}

pub(super) fn copy_work(sources: Vec<PathBuf>, dest: PathBuf, moving: bool) -> Work {
    let policy = Ask::default().policy(None, &dest);
    let paths = sources.into_iter().map(|p| s(&p)).collect();
    Work::Transfer {
        moving,
        paths,
        dest,
        selection: None,
        destination: None,
        policy,
    }
}

pub(super) fn archive_work(
    compressing: bool,
    paths: Vec<String>,
    archive: PathBuf,
    dest: PathBuf,
) -> Work {
    Work::Archive {
        compressing,
        paths,
        format: if compressing {
            "zip".into()
        } else {
            String::new()
        },
        archive,
        dest,
        formats: Arc::new(Formats::probe()),
        selection: None,
        password: String::new(),
        encrypt_names: false,
    }
}

pub(super) fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[test]
fn copy_and_move_allow_unrelated_and_beside_but_refuse_overlapping() {
    let d = TestDir::new("opscope-transfer");
    let (sw, sd, ssub) = (d.dir("sw"), d.dir("sw/sd"), d.dir("sw/sd/sub"));
    let (ssib, sin, sdeep) = (
        d.file("sw/s.txt", "s"),
        d.file("sw/sd/a.txt", "a"),
        d.file("sw/sd/sub/b.txt", "b"),
    );
    let (dw, dd, dsub) = (d.dir("dw"), d.dir("dw/dd"), d.dir("dw/dd/sub"));
    let (dsib, din, ddeep) = (
        d.file("dw/s.txt", "d"),
        d.file("dw/dd/x.txt", "x"),
        d.file("dw/dd/sub/y.txt", "y"),
    );
    let (other, ofile) = (d.dir("other"), d.file("other/f.txt", "f"));

    for (moving, state) in [
        (false, State::Running),
        (true, State::Running),
        (false, State::Waiting),
    ] {
        let mut ops = make_ops();
        push_job(
            &mut ops,
            1,
            "copy",
            state,
            Some(copy_work(vec![sd.clone()], dd.clone(), moving)),
        );
        for dir in [&other, &sw, &dw] {
            assert!(!blocks_mkdir(&ops, &s(dir), "fresh", None));
            assert!(!blocks_newfile(&ops, &s(dir), "fresh.txt"));
        }
        assert!(!blocks_mkdir(&ops, &s(d.path()), "top_new", None));
        for f in [&ofile, &ssib, &dsib] {
            assert!(!blocks_rename(&ops, &s(f), "renamed.txt"));
        }
        for (p, to) in [
            (&sd, "sd2"),
            (&ssib, "sd"),
            (&sin, "a2"),
            (&sdeep, "b2"),
            (&sw, "sw2"),
            (&dd, "dd2"),
            (&dsib, "dd"),
            (&din, "x2"),
            (&ddeep, "y2"),
            (&dw, "dw2"),
        ] {
            assert!(blocks_rename(&ops, &s(p), to));
        }
        assert!(blocks_mkdir(&ops, &s(&sw), "sd", None));
        for dir in [&sd, &ssub, &dd, &dsub] {
            assert!(blocks_mkdir(&ops, &s(dir), "x", None));
            assert!(blocks_newfile(&ops, &s(dir), "x.txt"));
        }
    }
}

#[test]
fn compress_extract_and_duplicate_protect_target_holding_folders() {
    let d = TestDir::new("opscope-archive");
    let (src, item, ssib) = (
        d.dir("src"),
        d.file("src/item.txt", "i"),
        d.file("src/sib.txt", "s"),
    );
    let (out, osib, other) = (d.dir("out"), d.file("out/other.txt", "o"), d.dir("other"));

    let mut ops = make_ops();
    let w = archive_work(true, vec![s(&item)], PathBuf::new(), out.join("pack.zip"));
    push_job(&mut ops, 1, "compress", State::Running, Some(w));
    assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    assert!(!blocks_rename(&ops, &s(&ssib), "sib2.txt"));
    assert!(blocks_rename(&ops, &s(&item), "item2.txt"));
    assert!(blocks_rename(&ops, &s(&src), "src2"));
    assert!(blocks_mkdir(&ops, &s(&out), "notes", None));
    assert!(blocks_newfile(&ops, &s(&out), "pack.zip"));
    assert!(blocks_rename(&ops, &s(&osib), "other2.txt"));
    assert!(blocks_rename(&ops, &s(&out), "out2"));

    let (adir, afile, asib) = (
        d.dir("arc"),
        d.file("arc/bundle.zip", "z"),
        d.file("arc/sib.txt", "s"),
    );
    let alink = d.join("link.zip");
    std::os::unix::fs::symlink(&afile, &alink).unwrap();
    let (ep, esub) = (d.dir("ep"), d.dir("ep/sub"));
    let mut ops = make_ops();
    let w = archive_work(false, vec![], alink, ep.join("bundle"));
    push_job(&mut ops, 2, "extract", State::Running, Some(w));
    assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    assert!(!blocks_rename(&ops, &s(&asib), "sib2.txt"));
    assert!(blocks_rename(&ops, &s(&afile), "bundle2.zip"));
    assert!(blocks_rename(&ops, &s(&adir), "arc2"));
    assert!(blocks_mkdir(&ops, &s(&ep), "x", None));
    assert!(blocks_mkdir(&ops, &s(&esub), "x", None));
    assert!(blocks_rename(&ops, &s(&ep), "ep2"));

    let mut dup = make_ops();
    let (id, _) = dup.claim_transfer();
    dup.live_scope = duplicate_scope(std::slice::from_ref(&item), &s(&item)).map(|sc| (id, sc));
    assert!(!blocks_mkdir(&dup, &s(&other), "ok", None));
    assert!(blocks_mkdir(&dup, &s(&src), "inside", None));
}

#[test]
fn trash_symlinks_case_trim_hardlink_auto_folder_and_unknown_scopes() {
    let d = TestDir::new("opscope-edges");
    let trash = d.dir("trash");
    crate::backend::hometrash::set_test_trash_root(Some(trash.clone()));
    let (bdir, victim) = (d.dir("box"), d.dir("box/victim"));
    let (report, sib, other) = (
        d.file("box/Report.pdf", "r"),
        d.file("box/sib.txt", "s"),
        d.dir("other"),
    );
    let hard1 = d.file("other/hard1.txt", "h");
    std::fs::hard_link(&hard1, other.join("hard2.txt")).unwrap();
    let (lvic, lbox) = (d.join("lv"), d.join("lb"));
    std::os::unix::fs::symlink(&victim, &lvic).unwrap();
    std::os::unix::fs::symlink(&bdir, &lbox).unwrap();

    let mut ops = make_ops();
    let (id, _) = ops.claim_transfer();
    ops.live_scope = trash_scope(&[victim.clone(), report.clone()]).map(|sc| (id, sc));
    assert!(!blocks_mkdir(&ops, &s(&other), "ok", None));
    assert!(!blocks_rename(&ops, &s(&sib), "sib2.txt"));
    for dir in [&victim, &lvic, &trash] {
        assert!(blocks_mkdir(&ops, &s(dir), "x", None));
    }
    for (p, to) in [
        (&bdir, "b2"),
        (&trash, "t2"),
        (&sib, "REPORT.PDF"),
        (&hard1, "h2"),
    ] {
        assert!(blocks_rename(&ops, &s(p), to));
    }
    assert!(blocks_newfile(&ops, &s(&bdir), "REPORT.PDF"));
    assert!(blocks_newfile(&ops, &s(&bdir), "report.pdf. "));

    let mut sym = make_ops();
    push_job(
        &mut sym,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![lbox.join("victim")], other.clone(), false)),
    );
    assert!(blocks_rename(&sym, &s(&lbox), "lb2"));
    assert!(blocks_rename(&sym, &s(&bdir), "b2"));
    assert!(blocks_mkdir(&sym, &s(&victim), "inside", None));

    let (adir, nf2) = (d.dir("auto"), d.dir("auto/New Folder 2"));
    let mut auto = make_ops();
    push_job(
        &mut auto,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![nf2], other.clone(), false)),
    );
    assert!(blocks_mkdir(&auto, &s(&adir), "", None));
    assert!(!blocks_mkdir(&auto, &s(&adir), "Other", None));

    let mut unk = make_ops();
    unk.claim_transfer();
    assert!(blocks_mkdir(&unk, &s(&other), "x", None));
    let mut adopted = make_ops();
    push_job(&mut adopted, 1, "copy", State::Running, None);
    assert!(blocks_mkdir(&adopted, &s(&other), "x", None));
    crate::backend::hometrash::set_test_trash_root(None);
}

#[test]
fn bind_mount_and_remote_mount_rules_hold_without_remote_syscalls() {
    let d = TestDir::new("opscope-mounts");
    let (real, real_sub, bind_sub) = (d.dir("real"), d.dir("real/sub"), d.dir("bind_sub"));
    let (other, rp) = (d.dir("other"), d.dir("mnt"));
    let (rc, rsc, bsc) = (
        real.canonicalize().unwrap(),
        real_sub.canonicalize().unwrap(),
        bind_sub.canonicalize().unwrap(),
    );
    let rpc = rp.canonicalize().unwrap();
    let rem_c = rpc.join("sshfs");

    let table = MountTable::parse(&format!(
        "1 0 8:1 / / rw - ext4 /dev/vda rw\n\
         2 1 8:1 {} {} rw - ext4 /dev/vda rw\n\
         3 1 0:99 / {} rw - fuse.sshfs host:/export rw\n",
        rsc.display(),
        bsc.display(),
        rem_c.display(),
    ));
    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(vec![rc], other.clone(), false)),
    );
    assert!(blocks_in(&ops, (&bsc, None, Some("new"), None), &table));

    let mut rem = make_ops();
    let w = copy_work(vec![rem_c.join("big.bin")], rem_c.join("dst"), false);
    push_job(&mut rem, 1, "copy", State::Running, Some(w));
    assert!(!blocks_in(&rem, (&other, None, Some("ok"), None), &table));
    assert!(blocks_in(
        &rem,
        (&rem_c.join("other"), None, Some("x"), None),
        &table
    ));
    assert!(blocks_in(
        &rem,
        (&rpc, Some(&rem_c), Some("s2"), None),
        &table
    ));
    assert!(blocks_in(
        &rem,
        (rpc.parent().unwrap(), Some(&rpc), Some("m2"), None),
        &table
    ));
}

#[test]
fn large_50k_batch_resolves_parent_once_and_undo_order_reverses_both() {
    let d = TestDir::new("opscope-50k-undo");
    let (src, dst, other) = (d.dir("src"), d.dir("dst"), d.dir("other"));
    let (sf, rme, pf) = (
        d.file("src/item.txt", "payload"),
        d.file("other/a.txt", "a"),
        d.file("other/p.txt", "p"),
    );
    let sources: Vec<PathBuf> = (0..50_000)
        .map(|i| src.join(format!("f{i:05}.txt")))
        .collect();

    let mut ops = make_ops();
    push_job(
        &mut ops,
        1,
        "copy",
        State::Running,
        Some(copy_work(sources, dst.clone(), false)),
    );
    for (expect, dir, name) in [
        (false, &other, "newdir"),
        (false, &src, "beside.txt"),
        (true, &src, "f49999.txt"),
    ] {
        walk::RESOLVE_CALLS.with(|c| c.set(0));
        assert_eq!(blocks_newfile(&ops, &s(dir), name), expect);
        assert!(walk::RESOLVE_CALLS.with(|c| c.get()) <= 4);
    }

    let mut buf = Vec::new();
    do_undo(&mut buf, &mut ops);
    assert!(String::from_utf8_lossy(&buf).contains("already running"));
    buf.clear();
    do_permissions_batch(&mut buf, &mut ops, vec![s(&pf)], vec!["600".into()], 1);
    assert!(String::from_utf8_lossy(&buf).contains("already running"));

    buf.clear();
    do_mkdir(&mut buf, &mut ops, &s(&other), "sub", None);
    assert!(String::from_utf8_lossy(&buf).contains(r#""t":"made","ok":true"#));
    buf.clear();
    crate::backend::renamework::test_request(&mut buf, &mut ops, |out, o| {
        crate::backend::opsdispatch::do_rename(out, o, &s(&rme), "b.txt")
    });
    assert!(String::from_utf8_lossy(&buf).contains(r#""t":"renamed","ok":true"#));

    let copied = dst.join("item.txt");
    std::fs::copy(&sf, &copied).unwrap();
    let id = crate::backend::undo::ItemIdentity::inspect(&sf).unwrap();
    let step = crate::backend::undo::copied(&sf, &copied, id).unwrap();
    ops.journal.push(crate::backend::undo::Entry {
        op: "copy".into(),
        steps: vec![step],
    });
    ops.jobs.rows[0].state = State::Done;
    for expect in ["copy", "rename", "mkdir"] {
        buf.clear();
        do_undo(&mut buf, &mut ops);
        assert!(String::from_utf8_lossy(&buf).contains(&format!(r#""op":"{expect}""#)));
    }
    assert!(!copied.exists() && rme.exists() && !other.join("sub").exists());
}
