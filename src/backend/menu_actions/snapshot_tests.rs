use super::*;
use crate::backend::{fifotest::BOUND, testdir::TestDir};
use crate::jsondoc::{parse, Json};
use std::sync::LazyLock;
use std::time::Duration;

pub(super) type ReadHidden = Box<dyn FnOnce(&Path) -> Option<crate::backend::scan::dot_hidden::Names> + Send>;

pub(super) struct CompareHook {
    pub(super) mounts: String,
    pub(super) deadline: Duration,
    pub(super) read: ReadHidden,
}

static COMPARE_HOOKS: LazyLock<Mutex<HashMap<PathBuf, CompareHook>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn take_compare_hook(parent: &Path) -> Option<CompareHook> {
    COMPARE_HOOKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(parent)
}

struct HookGuard {
    parent: PathBuf,
    release: Option<std::sync::mpsc::Sender<()>>,
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        COMPARE_HOOKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.parent);
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        crate::backend::iomount::clear_stuck(&self.parent);
    }
}

fn next_reply(rx: &std::sync::mpsc::Receiver<OpMsg>) -> Json {
    let OpMsg::Meta { line } = rx.recv_timeout(BOUND).unwrap() else {
        panic!("expected a menu reply");
    };
    let doc = parse(&line).unwrap();
    assert_eq!(doc.get("ok").and_then(Json::as_bool), Some(true), "{line}");
    doc
}

#[test]
fn menu_actions_compare_reports_only_the_first_items_hidden_rule() {
    let dir = TestDir::new("menu-compare-hidden");
    dir.file(".hidden", "quiet.txt\n");
    let quiet = dir.file("quiet.txt", "quiet").exact_text().into_owned();
    let plain = dir.file("plain.txt", "plain").exact_text().into_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    for (id, first, second, expected) in
        [(1, &quiet, &plain, Some(true)), (2, &plain, &quiet, None)]
    {
        assert!(menu.request(
            format!(r#"{{"c":"menuaction","op":"snapshot","id":{id}}}"#),
            vec![first.clone(), second.clone()],
            None,
        ));
        assert!(next_reply(&rx).get("ruleHidden").is_none());
        for op in ["validate", "activate"] {
            assert!(menu.request(
                format!(r#"{{"c":"menuaction","op":"{op}","id":{id},"action":"compare"}}"#),
                Vec::new(),
                None,
            ));
            assert_eq!(
                next_reply(&rx).get("ruleHidden").and_then(Json::as_bool),
                expected,
                "{op} {first}"
            );
        }
        assert!(menu.request(
            format!(r#"{{"c":"menuaction","op":"validate","id":{id},"action":"copy"}}"#),
            Vec::new(),
            None,
        ));
        assert!(next_reply(&rx).get("ruleHidden").is_none());
    }
}

#[test]
fn menu_actions_compare_stalled_hidden_lookup_releases_worker() {
    let dir = TestDir::new("menu-compare-stalled");
    dir.file(".hidden", "quiet.txt\n");
    let quiet = dir.file("quiet.txt", "quiet").exact_text().into_owned();
    let plain = dir.file("plain.txt", "plain").exact_text().into_owned();
    let mounts = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n",
        dir.path().display()
    );
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    COMPARE_HOOKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(
            dir.path().to_path_buf(),
            CompareHook {
                mounts,
                deadline: Duration::from_millis(100),
                read: Box::new(move |parent| {
                    let _ = started_tx.send(());
                    let _ = release_rx.recv();
                    crate::backend::scan::dot_hidden::read(parent)
                }),
            },
        );
    let _guard = HookGuard {
        parent: dir.path().to_path_buf(),
        release: Some(release_tx),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":1}"#.into(),
        vec![quiet, plain],
        None,
    ));
    assert!(next_reply(&rx).get("ruleHidden").is_none());
    assert!(menu.request(
        r#"{"c":"menuaction","op":"validate","id":1,"action":"compare"}"#.into(),
        Vec::new(),
        None,
    ));
    assert!(started_rx.recv_timeout(BOUND).is_ok());
    assert!(next_reply(&rx).get("ruleHidden").is_none());
    assert!(menu.request(
        r#"{"c":"menuaction","op":"validate","id":1,"action":"copy"}"#.into(),
        Vec::new(),
        None,
    ));
    assert!(next_reply(&rx).get("ruleHidden").is_none());
}

#[test]
fn gvfs_listing_snapshot_skips_lstat_but_mutating_actions_still_check_disk() {
    let sandbox = TestDir::new("menu-gvfs-listed");
    let share = sandbox.dir("smb-share:server=nas,share=lab/dir");
    let real = sandbox.file("smb-share:server=nas,share=lab/dir/real.txt", "hello");
    let real_meta = real.symlink_metadata().unwrap();
    let missing = share.join("ghost.txt");
    let bridge = sandbox.path().to_str().unwrap();

    let mut listing = crate::backend::listing::Listing::new();
    let i_real = listing.push_entry("real.txt", false, false).unwrap();
    listing.gio_meta.push(crate::backend::listing::GioMeta {
        name_off: listing.spans[i_real].off,
        mode: real_meta.mode(),
        size: real_meta.len(),
        mtime: real_meta.mtime(),
    });
    let i_missing = listing.push_entry("ghost.txt", false, false).unwrap();
    listing.gio_meta.push(crate::backend::listing::GioMeta {
        name_off: listing.spans[i_missing].off,
        mode: 0o100700,
        size: 12,
        mtime: 1_700_000_000,
    });

    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        let paths = vec![
            real.to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
        ];
        let listed = Listed {
            dev: Some(real_meta.dev()),
            items: listing.gio_for_paths(&share, &paths),
            cursor: None,
        };
        let mut snap = Snapshot::default();
        let reply = snap.handle_request_listed(
            r#"{"op":"snapshot","id":3}"#,
            paths,
            None,
            listed,
            &Registry::default(),
            &Cancellation::default(),
        );
        assert!(reply.contains(r#""ok":true"#), "ghost file proves zero lstat: {reply}");
        assert_eq!(crate::json::field_usize_array(&reply, "kinds"), [0o100000, 0o100000]);

        // Mutating and validating actions still run fresh lstat via item.current().
        let validated = snap.handle(r#"{"op":"validate","id":3,"action":"rename"}"#, vec![]);
        assert!(
            validated.contains("Selected item moved or disappeared; reopen the menu."),
            "validate must still lstat on GVFS: {validated}"
        );
        let prep = snap.handle(r#"{"op":"prepareDelete","id":3}"#, vec![]);
        assert!(
            prep.contains("Selected item moved or disappeared; reopen the menu."),
            "prepareDelete must still lstat on GVFS: {prep}"
        );

        // A real GVFS file that grows or is replaced after listing still passes properties and prepareDelete,
        // matching gvfsd-fuse (which keeps one inode per path); a kind swap (file -> dir) is refused.
        let one_path = vec![real.to_string_lossy().into_owned()];
        let one_listed = Listed {
            dev: Some(real_meta.dev()),
            items: listing.gio_for_paths(&share, &one_path),
            cursor: None,
        };
        let mut snap_real = Snapshot::default();
        let ok_snap = snap_real.handle_request_listed(
            r#"{"op":"snapshot","id":4}"#,
            one_path,
            None,
            one_listed,
            &Registry::default(),
            &Cancellation::default(),
        );
        assert!(ok_snap.contains(r#""ok":true"#), "{ok_snap}");
        std::fs::write(&real, "hello world grown").unwrap();
        let ok_props = snap_real.handle(r#"{"op":"properties","id":4}"#, vec![]);
        assert!(ok_props.contains(r#""ok":true"#), "grown GVFS file must keep working: {ok_props}");
        let ok_del = snap_real.handle(r#"{"op":"prepareDelete","id":4}"#, vec![]);
        assert!(ok_del.contains(r#""ok":true"#), "grown GVFS file prepareDelete must work: {ok_del}");
        let replacement = share.join("real.new");
        std::fs::write(&replacement, "replaced body").unwrap();
        std::fs::rename(&replacement, &real).unwrap();
        let ok_rep = snap_real.handle(r#"{"op":"validate","id":4,"action":"rename"}"#, vec![]);
        assert!(ok_rep.contains(r#""ok":true"#), "replaced GVFS file must keep working: {ok_rep}");
        std::fs::remove_file(&real).unwrap();
        std::fs::create_dir(&real).unwrap();
        let kind_changed = snap_real.handle(r#"{"op":"validate","id":4,"action":"rename"}"#, vec![]);
        assert!(
            kind_changed.contains("Selected item changed; reopen the menu."),
            "kind swap on GVFS must be refused: {kind_changed}"
        );
    });
}

// 50 settled GVFS names plus 2 extensionless ones (none on disk): zero lstat, one gio info for the 2.
#[test]
fn gvfs_applications_asks_gio_only_for_unsettled_names_without_lstat() {
    let fixture = TestDir::new("menu-gvfs-apps");
    let table = crate::backend::menu_many::table::table(&[
        ("*.txt", "text/plain", false),
        ("*.md", "text/markdown", false),
    ]);
    std::fs::write(fixture.dir("mime").join("mime.cache"), table).unwrap();
    fixture.script(
        "gio",
        r#"#!/bin/sh
echo "$1 $(($# - 2))" >> "$FLEA_TEST_SCOPE_ROOT/asked"
[ "$1" = info ] || exit 0
shift 2
for path; do printf '  standard::content-type: application/x-asked\n'; done
"#,
    );
    let test = "backend::menu_actions::snapshot::tests::gvfs_applications_child";
    let output = crate::open::scope_tests::scope_child(&fixture, test).output();
    crate::open::scope_tests::assert_scope_child(output.unwrap());
    let asked = std::fs::read_to_string(fixture.join("asked")).unwrap();
    assert_eq!(
        asked, "info 2
mime 0
mime 0
mime 0
mime 0
",
        "multi-selection asks gio info only for the 2 unsettled names, single .txt asks none"
    );
}

#[test]
fn gvfs_applications_child() {
    let Some(root) = crate::open::scope_tests::scope_root() else {
        return;
    };
    let share = root.join("smb-share:server=nas,share=lab/dir");
    let mut listing = crate::backend::listing::Listing::new();
    let mut paths = Vec::new();
    for i in 0..52 {
        let name = if i < 2 {
            format!("noext_{i}")
        } else if i % 2 == 0 {
            format!("f{i:02}.txt")
        } else {
            format!("f{i:02}.md")
        };
        let row = listing.push_entry(&name, false, false).unwrap();
        listing.gio_meta.push(crate::backend::listing::GioMeta {
            name_off: listing.spans[row].off,
            mode: 0o100700,
            size: 16,
            mtime: 1_700_000_000,
        });
        paths.push(share.join(&name).to_string_lossy().into_owned());
    }
    let bridge = root.to_str().unwrap();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        let listed = Listed {
            dev: Some(1),
            items: listing.gio_for_paths(&share, &paths),
            cursor: None,
        };
        let mut snap = Snapshot::default();
        let r1 = snap.handle_request_listed(
            r#"{"op":"snapshot","id":5}"#,
            paths.clone(),
            None,
            listed,
            &Registry::default(),
            &Cancellation::default(),
        );
        assert!(r1.contains(r#""ok":true"#), "{r1}");
        let r2 = snap.handle(r#"{"op":"applications","id":5}"#, vec![]);
        assert!(r2.contains(r#""ok":true"#), "{r2}");

        // Single settled GVFS file also needs zero lstat and zero gio info.
        let one = vec![paths[2].clone()];
        let one_listed = Listed {
            dev: Some(1),
            items: listing.gio_for_paths(&share, &one),
            cursor: None,
        };
        let mut snap1 = Snapshot::default();
        assert!(snap1
            .handle_request_listed(
                r#"{"op":"snapshot","id":6}"#,
                one,
                None,
                one_listed,
                &Registry::default(),
                &Cancellation::default(),
            )
            .contains(r#""ok":true"#));
        let r3 = snap1.handle(r#"{"op":"applications","id":6}"#, vec![]);
        assert!(r3.contains(r#""ok":true"#), "{r3}");
    });
}

#[test]
fn gvfs_shortcut_row_without_unix_mode_falls_through_to_lstat_and_passes_current() {
    let dir = TestDir::new("menu-gvfs-shortcut");
    let share = dir.dir("google-drive:host=gmail.com,user=u");
    let target = dir.file("target", "doc");
    let shortcut = share.join("MyDoc");
    std::os::unix::fs::symlink(&target, &shortcut).unwrap();
    let gio_out = "google-drive://u@gmail.com/MyDoc\t0\t(shortcut)\ttime::modified=1700000000\n";
    let listing =
        crate::backend::gvfslist::build_listing(gio_out, false, share.to_str().unwrap()).unwrap();
    let doc_path = shortcut.exact_text().into_owned();
    let items = listing.gio_for_paths(&share, std::slice::from_ref(&doc_path));
    let meta = items[0].expect("gio metadata present for shortcut row");
    assert_ne!(
        meta.mode & 0o170000,
        0o100000,
        "shortcut row must not be classified as S_IFREG"
    );
    let bridge = dir.path().to_str().unwrap();
    crate::backend::gvfsroot::with_test_bridge(bridge, || {
        let mut snap = Snapshot::default();
        let listed = Listed {
            dev: listing.base_ino.map(|_| listing.base_dev),
            items,
            cursor: None,
        };
        let r1 = snap.handle_request_listed(
            r#"{"op":"snapshot","id":9}"#,
            vec![doc_path],
            None,
            listed,
            &Registry::default(),
            &Cancellation::default(),
        );
        assert!(r1.contains(r#""ok":true"#), "{r1}");
        // Validate runs Selected::current(); a misclassified S_IFREG would refuse with "Selected item changed".
        let r2 = snap.handle(r#"{"op":"validate","id":9,"action":"rename"}"#, vec![]);
        assert!(
            r2.contains(r#""ok":true"#),
            "shortcut row must pass Selected::current without refusal: {r2}"
        );
    });
}
