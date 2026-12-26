use super::test_seams::{DeadlineGuard, HoldGuard};
use super::*;
use crate::backend::menu_actions::MenuActions;
use crate::backend::opsreq::OpMsg;
use crate::backend::testdir::TestDir;
use crate::json::{field_bool, field_str, field_usize};
use std::sync::mpsc::Receiver;

const WAIT: Duration = Duration::from_secs(5);

fn remote_body(mount: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs s:/r rw\n",
        mount.display()
    )
}

fn recv_id(rx: &Receiver<OpMsg>, want: usize) -> String {
    let end = Instant::now() + WAIT;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "timed out waiting for menu reply id={want}"
        );
        let line = match rx.recv_timeout(left).expect("menu reply") {
            OpMsg::Meta { line } | OpMsg::MenuDeleteDone { line } => line,
            _ => continue,
        };
        if field_usize(&line, "id") == Some(want) {
            return line;
        }
    }
}

fn snap_req(menu: &MenuActions, id: usize, path: &Path) {
    let line = format!(r#"{{"c":"menuaction","op":"snapshot","id":{id}}}"#);
    assert!(menu.request(line, vec![path.to_string_lossy().into()], None));
}

fn op_req(menu: &MenuActions, line: String) {
    assert!(menu.request(line, Vec::new(), None));
}

#[test]
fn local_menu_answers_while_remote_snapshot_is_held() {
    let remote = TestDir::new("menu-rem-snap-r");
    let local = TestDir::new("menu-rem-snap-l");
    let rfile = remote.file("r.txt", "remote");
    let lfile = local.file("l.txt", "local");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let (_hold, _hits, started, _release) =
        HoldGuard::install(rfile.clone(), Some(remote.path().to_path_buf()));
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    snap_req(&menu, 5, &rfile);
    started.recv_timeout(WAIT).expect("remote snapshot entered");
    snap_req(&menu, 99, &lfile);
    assert!(field_bool(&recv_id(&rx, 99), "ok"));
}

#[test]
fn local_menu_answers_while_remote_ops_are_held() {
    for op in [
        "properties",
        "facts",
        "applications",
        "openWith",
        "prepareDelete",
    ] {
        let remote = TestDir::new(&format!("menu-rem-{op}-r"));
        let local = TestDir::new(&format!("menu-rem-{op}-l"));
        let rfile = remote.file("r.txt", "remote");
        let lfile = local.file("l.txt", "local");
        let _body = iomount::test_hold_body(remote_body(remote.path()));
        let (tx, rx) = std::sync::mpsc::channel();
        let menu = MenuActions::new(tx);

        snap_req(&menu, 10, &rfile);
        assert!(field_bool(&recv_id(&rx, 10), "ok"), "{op}: remote snapshot");

        let (_hold, _hits, started, _release) =
            HoldGuard::install(rfile.clone(), Some(remote.path().to_path_buf()));
        let req = match op {
            "openWith" => {
                r#"{"c":"menuaction","op":"openWith","id":10,"application":"missing.desktop"}"#
                    .into()
            }
            "applications" => {
                r#"{"c":"menuaction","op":"applications","id":10,"installed":false}"#.into()
            }
            _ => format!(r#"{{"c":"menuaction","op":"{op}","id":10}}"#),
        };
        op_req(&menu, req);
        started.recv_timeout(WAIT).expect("remote op entered");

        snap_req(&menu, 99, &lfile);
        assert!(field_bool(&recv_id(&rx, 99), "ok"), "{op}: local snapshot");
        if op != "openWith" {
            let local_req = if op == "applications" {
                r#"{"c":"menuaction","op":"applications","id":99,"installed":false}"#.into()
            } else {
                format!(r#"{{"c":"menuaction","op":"{op}","id":99}}"#)
            };
            op_req(&menu, local_req);
            assert!(field_bool(&recv_id(&rx, 99), "ok"), "{op}: local op");
        }
    }
}

#[test]
fn timed_out_remote_snapshot_marks_mount_stuck_skips_repeat_and_recovers() {
    let remote = TestDir::new("menu-rem-stuck");
    let rfile = remote.file("r.txt", "remote");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let _deadline = DeadlineGuard::set(remote.path().to_path_buf(), Duration::from_millis(50));
    let (hold, hits, started, release) =
        HoldGuard::install(rfile.clone(), Some(remote.path().to_path_buf()));
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    snap_req(&menu, 1, &rfile);
    started.recv_timeout(WAIT).expect("first remote stat");
    let first = recv_id(&rx, 1);
    assert!(!field_bool(&first, "ok"), "{first}");
    assert!(iomount::is_stuck(remote.path(), iomount::STUCK_TTL));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    snap_req(&menu, 2, &rfile);
    assert!(!field_bool(&recv_id(&rx, 2), "ok"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let _ = release.send(());
    drop(hold);
    snap_req(&menu, 3, &rfile);
    assert!(field_bool(&recv_id(&rx, 3), "ok"));
}

#[test]
fn timed_out_remote_facts_marks_mount_stuck_and_skips_repeat() {
    let remote = TestDir::new("menu-rem-facts-stuck");
    let rfile = remote.file("r.txt", "remote");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let _deadline = DeadlineGuard::set(remote.path().to_path_buf(), Duration::from_millis(50));
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    snap_req(&menu, 1, &rfile);
    assert!(field_bool(&recv_id(&rx, 1), "ok"));

    let (_hold, hits, started, _release) =
        HoldGuard::install(rfile.clone(), Some(remote.path().to_path_buf()));
    op_req(&menu, r#"{"c":"menuaction","op":"facts","id":1}"#.into());
    started.recv_timeout(WAIT).expect("remote facts entered");
    assert!(!field_bool(&recv_id(&rx, 1), "ok"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    op_req(&menu, r#"{"c":"menuaction","op":"facts","id":1}"#.into());
    assert!(!field_bool(&recv_id(&rx, 1), "ok"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn local_paths_have_no_remote_mounts_and_run_inline() {
    let local = TestDir::new("menu-local-inline");
    let lfile = local.file("a.txt", "hello");
    let _body = iomount::test_hold_body("1 0 8:1 / / rw - ext4 /dev/a rw\n".into());
    let snap = capture_mounts();
    let mounts = mounts_for(
        "snapshot",
        r#"{"c":"menuaction","op":"snapshot","id":1}"#,
        &[lfile.to_string_lossy().into()],
        None,
        &Snapshot::default(),
        snap.as_ref(),
    );
    assert!(mounts.is_empty(), "local path must stay inline: {mounts:?}");
}

#[test]
fn remote_delete_frees_menu_slot_without_reporting_early_success() {
    let remote = TestDir::new("menu-rem-del-r");
    let local = TestDir::new("menu-rem-del-l");
    let rfile = remote.file("r.txt", "remote");
    let lfile = local.file("l.txt", "local");
    let _body = iomount::test_hold_body(remote_body(remote.path()));
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    snap_req(&menu, 20, &rfile);
    assert!(field_bool(&recv_id(&rx, 20), "ok"));
    op_req(
        &menu,
        r#"{"c":"menuaction","op":"prepareDelete","id":20}"#.into(),
    );
    let token = field_usize(&recv_id(&rx, 20), "token").expect("delete token");

    let (_hold, _hits, started, release) =
        HoldGuard::install(rfile.clone(), Some(remote.path().to_path_buf()));
    op_req(
        &menu,
        format!(r#"{{"c":"menuaction","op":"delete","id":20,"token":{token}}}"#),
    );
    started.recv_timeout(WAIT).expect("remote delete entered");

    snap_req(&menu, 99, &lfile);
    assert!(field_bool(&recv_id(&rx, 99), "ok"));
    assert!(rx.try_recv().is_err());

    let _ = release.send(());
    let del_reply = loop {
        if let OpMsg::MenuDeleteDone { line } = rx.recv_timeout(WAIT).expect("delete completion") {
            break line;
        }
    };
    assert_eq!(field_usize(&del_reply, "id"), Some(20));
    assert_eq!(field_str(&del_reply, "op").as_deref(), Some("delete"));
}

#[test]
fn hung_remote_gio_is_bounded_and_never_launches_late() {
    const CHILD: &str = "FLEA_TEST_REMOTE_GIO_ROOT";
    if std::env::var_os(CHILD).is_none() {
        let root = TestDir::new("menu-rem-gio");
        let bin = root.dir("bin");
        let apps = root.dir("data/applications");
        root.dir("remote");
        root.dir("local");
        root.file("remote/r.txt", "remote");
        root.file("local/l.txt", "local");
        std::fs::write(
            apps.join("late.desktop"),
            "[Desktop Entry]\nType=Application\nName=Late\nExec=true %F\n",
        )
        .unwrap();
        let script = r#"#!/bin/sh
if [ "$1" = "launch" ]; then
  printf launched > "$FLEA_TEST_REMOTE_GIO_ROOT/launched"
  exit 0
fi
for arg in "$@"; do
  case "$arg" in
    "$FLEA_TEST_REMOTE_GIO_ROOT/remote/"*)
      printf entered > "$FLEA_TEST_REMOTE_GIO_ROOT/entered"
      exec /usr/bin/sleep 30
      ;;
  esac
done
if [ "$1" = "info" ]; then printf '  standard::content-type: text/plain\n'; fi
exit 0
"#;
        flea::executable_file::write(&bin.join("gio"), script.as_bytes(), 0o700).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "backend::menu_actions::remote::tests::hung_remote_gio_is_bounded_and_never_launches_late",
                "--nocapture",
            ])
            .env(CHILD, root.path())
            .env("XDG_DATA_HOME", root.join("data"))
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .status()
            .unwrap();
        assert!(status.success(), "isolated remote gio test failed");
        return;
    }
    let root = PathBuf::from(std::env::var_os(CHILD).unwrap());
    let remote = root.join("remote");
    let rfile = remote.join("r.txt");
    let lfile = root.join("local/l.txt");
    let _body = iomount::test_hold_body(remote_body(&remote));
    let _deadline = DeadlineGuard::set(remote.clone(), Duration::from_millis(250));
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    snap_req(&menu, 1, &rfile);
    assert!(field_bool(&recv_id(&rx, 1), "ok"));
    op_req(
        &menu,
        r#"{"c":"menuaction","op":"applications","id":1,"installed":false}"#.into(),
    );
    let first = recv_id(&rx, 1);
    assert!(root.join("entered").is_file(), "gio info should have run");
    assert!(!field_bool(&first, "ok"), "{first}");

    snap_req(&menu, 2, &lfile);
    assert!(field_bool(&recv_id(&rx, 2), "ok"));
    op_req(
        &menu,
        r#"{"c":"menuaction","op":"applications","id":2,"installed":false}"#.into(),
    );
    assert!(field_bool(&recv_id(&rx, 2), "ok"));

    iomount::clear_stuck(&remote);
    snap_req(&menu, 3, &rfile);
    assert!(field_bool(&recv_id(&rx, 3), "ok"));
    let (_hold, _hits, started, release) = HoldGuard::install(rfile.clone(), Some(remote.clone()));
    op_req(
        &menu,
        r#"{"c":"menuaction","op":"openWith","id":3,"application":"late.desktop"}"#.into(),
    );
    started.recv_timeout(WAIT).expect("openWith stat entered");
    assert!(!field_bool(&recv_id(&rx, 3), "ok"));
    let _ = release.send(());
    std::thread::sleep(Duration::from_millis(50));
    assert!(!root.join("launched").exists());
}

#[test]
fn worker_panic_reports_error_without_marking_mount_stuck() {
    let mount = PathBuf::from("/fake-panic-menu-mount");
    let cancel = Cancellation::default().next();
    let wake = CancelWake::default();
    let outcome: Outcome<()> = run(
        std::slice::from_ref(&mount),
        Duration::from_secs(2),
        &cancel,
        &wake,
        || {},
        |_| panic!("simulated remote menu worker panic"),
    );
    assert!(matches!(outcome, Outcome::Stopped));
    assert!(!iomount::is_stuck(&mount, iomount::STUCK_TTL));
}

#[test]
fn mounts_for_100_files_in_one_folder_walks_parent_links_once() {
    let d = TestDir::new("menu-remote-100-link-walks");
    d.dir("batch");
    let paths: Vec<String> = (0..100)
        .map(|i| d.file(&format!("batch/f{i:03}.txt"), "body").to_string_lossy().into_owned())
        .collect();
    let _body = iomount::test_hold_body(remote_body(Path::new("/mnt/nas")));
    let snap = capture_mounts();
    mountinfo::test_reset_link_reads();
    let found = mounts_for("snapshot", r#"{"c":"menuaction","op":"snapshot","id":1}"#, &paths, Some(&paths[0]), &Snapshot::default(), snap.as_ref());
    assert!(found.is_empty());
    let snap_reads = mountinfo::test_link_reads().len();
    assert!(snap_reads <= 20, "snapshot mounts_for 100 files must walk parent once, got {snap_reads}");
    let items: Vec<super::super::Selected> = paths.iter().map(|p| super::super::Selected::inspect(p).unwrap()).collect();
    let state = Snapshot { id: 1, items, ..Snapshot::default() };
    for op in ["applications", "openWith", "prepareDelete", "delete"] {
        let line = format!(r#"{{"c":"menuaction","op":"{op}","id":1}}"#);
        mountinfo::test_reset_link_reads();
        let found = mounts_for(op, &line, &[], None, &state, snap.as_ref());
        let reads = mountinfo::test_link_reads().len();
        assert!(found.is_empty(), "{op} must stay local");
        assert!(reads <= 20, "{op} mounts_for 100 files must walk parent once, got {reads}");
    }
}

#[test]
fn mounts_for_preserves_mountpoints_and_links_into_cut_server() {
    use std::os::unix::fs::symlink;
    let d = TestDir::new("menu-remote-links-edge");
    let remote = d.dir("remote");
    let remote_sub = d.dir("remote/sub");
    d.file("remote/sub/inside.txt", "r");
    let local = d.dir("local");
    let link = local.join("link_to_remote");
    symlink(&remote_sub, &link).unwrap();
    let _body = iomount::test_hold_body(remote_body(&remote));
    let _stuck = iomount::test_hold_stuck(remote.clone());
    let snap = capture_mounts();

    let mp = remote.to_string_lossy().into_owned();
    assert_eq!(mounts_for("snapshot", r#"{"c":"menuaction","op":"snapshot","id":2}"#, &[mp], None, &Snapshot::default(), snap.as_ref()), vec![remote.clone()]);

    let inside = link.join("inside.txt").to_string_lossy().into_owned();
    mountinfo::test_reset_link_reads();
    assert_eq!(mounts_for("snapshot", r#"{"c":"menuaction","op":"snapshot","id":3}"#, &[inside], None, &Snapshot::default(), snap.as_ref()), vec![remote.clone()]);
    assert!(mountinfo::test_link_reads().iter().all(|p| !p.starts_with(&remote)));

    let state = Snapshot { id: 4, items: vec![super::super::Selected::inspect(&link.to_string_lossy()).unwrap()], ..Snapshot::default() };
    mountinfo::test_reset_link_reads();
    assert_eq!(mounts_for("applications", r#"{"c":"menuaction","op":"applications","id":4}"#, &[], None, &state, snap.as_ref()), vec![remote.clone()]);
    assert!(mountinfo::test_link_reads().iter().all(|p| !p.starts_with(&remote)));
}
