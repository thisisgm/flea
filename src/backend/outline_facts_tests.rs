//! The facts a folder open in place answers with, and the writes they guard once its name means something else.
use crate::backend::{events, iomount, mime::Db, opsdispatch, opsreq, testdir::TestDir};
use flea::protocol::{parse_reply_envelope, OpenFolder};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{mpsc::channel, Arc};
use std::time::Duration;

#[path = "outline_swap_tests.rs"]
mod outline_swap_tests;

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn identity(path: &Path) -> (u64, u64) {
    let meta = path.symlink_metadata().unwrap();
    (meta.dev(), meta.ino())
}

// Gives every folder its mode back on exit, so the sandbox's own removal can walk them.
struct Unlock(Vec<PathBuf>);

impl Drop for Unlock {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
    }
}

fn listed(base: &Path, open: &[&str]) -> Vec<OpenFolder> {
    let paths: Vec<String> = open
        .iter()
        .map(|name| format!("\"{}\"", text(&base.join(name))))
        .collect();
    let line = format!(r#"{{"c":"list","outlinePaths":[{}]}}"#, paths.join(","));
    let mime = Arc::new(Db::load());
    let (tx, _) = events::channel();
    let mut done = iomount::list_dir(
        text(base),
        false,
        32,
        line,
        mime.clone(),
        -1,
        tx,
        &iomount::mount_body(),
    )
    .unwrap();
    let say = |listing: &_| {
        let line = super::with_open(r#"{"t":"listed","n":1,"path":"/d"}"#.into(), listing);
        parse_reply_envelope(&line).unwrap().folder.open
    };
    let first = say(&done.listing);
    let sort = r#"{"c":"sort","by":"name","desc":true}"#;
    super::ordered(&mut done.listing, base, &mime, sort, &Default::default()).unwrap();
    assert_eq!(
        say(&done.listing),
        first,
        "a sort keeps what each folder answered"
    );
    first
}

#[test]
fn outline_facts_carry_each_open_folders_own_permission_and_directory() {
    for (parent, child) in [
        (0o755, 0o555),
        (0o555, 0o555),
        (0o555, 0o755),
        (0o755, 0o755),
    ] {
        let dir = TestDir::new("outline-facts");
        let base = dir.dir("base");
        let (a, b) = (dir.dir("base/A"), dir.dir("base/A/B"));
        dir.file("base/A/B/deep.txt", "x");
        let _unlock = Unlock(vec![base.clone(), a.clone(), b.clone()]);
        for (path, mode) in [(&b, parent), (&a, child), (&base, parent)] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        if parent == 0o555 && std::fs::write(base.join("probe"), "").is_ok() {
            println!("SKIP outline_facts permissions: root bypasses mode 0o555");
            return;
        }
        let folder = |name: &str, path: &Path, mode| OpenFolder {
            name: name.into(),
            writable: mode == 0o755,
            identity: Some(identity(path)),
        };
        assert_eq!(
            listed(&base, &["A", "A/B"]),
            [folder("A", &a, child), folder("A/B", &b, parent)],
            "parent {parent:o}, child {child:o}"
        );
        assert!(listed(&base, &[]).is_empty());
    }
}

// A was shown, then its name was taken by another folder or by a link to one.
fn replaced(root: &TestDir, link: bool) -> (PathBuf, (u64, u64), PathBuf) {
    let shown = root.dir("A");
    let held = identity(&shown);
    root.assert_contains(&shown);
    std::fs::rename(&shown, root.join("was-A")).unwrap();
    if link {
        let other = root.dir("other");
        symlink(&other, &shown).unwrap();
        return (shown, held, other);
    }
    root.dir("A");
    (shown.clone(), held, shown)
}

fn empty(path: &Path) -> bool {
    std::fs::read_dir(path).unwrap().next().is_none()
}

#[test]
fn outline_facts_refuse_every_paste_into_a_replaced_folder() {
    for link in [false, true] {
        let root = TestDir::new("outline-replaced");
        let source = root.file("source", "keep");
        let (shown, held, other) = replaced(&root, link);
        let (tx, rx) = channel();
        let mut ops = opsdispatch::Ops::new(tx);
        let refused = |out: &mut Vec<u8>, what: &str| {
            let reply = String::from_utf8(std::mem::take(out)).unwrap();
            assert!(
                reply.contains(opsreq::destdir::DEST_REPLACED),
                "{what}: {reply}"
            );
            assert!(empty(&other) && empty(&root.join("was-A")), "{what} wrote");
            assert_eq!(std::fs::read_to_string(&source).unwrap(), "keep");
        };
        let (mut out, paths, dest) = (Vec::new(), vec![text(&source)], text(&shown));
        for op in ["copy", "move"] {
            let into = (dest.as_str(), Some(held));
            let ask = Default::default();
            opsdispatch::start_transfer_into(&mut out, &mut ops, op, paths.clone(), into, ask);
            assert_eq!(ops.jobs.unfinished(), 0);
            refused(&mut out, op);
        }
        for op in ["relative", "absolute", "hard"] {
            let into = (dest.as_str(), Some(held));
            let ask = Default::default();
            crate::backend::linkheld::start(&mut out, &mut ops, None, op, paths.clone(), into, ask);
            refused(&mut out, op);
        }
        let line = format!(
            r#"{{"c":"pasteimage","dest":"{dest}","name":"i.png","destDev":{},"destIno":{}}}"#,
            held.0, held.1
        );
        let ask = crate::backend::pasteimage::Ask::parse(&line);
        crate::backend::pasteimage::start(&mut out, &mut ops, ask);
        refused(&mut out, "pasteimage");
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }
}

#[test]
fn outline_facts_land_a_paste_in_the_folder_that_was_shown() {
    let root = TestDir::new("outline-stands");
    let source = root.file("source", "payload");
    let shown = root.dir("A");
    let line = {
        let (dev, ino) = identity(&shown);
        format!(r#"{{"c":"transfer","destDev":{dev},"destIno":{ino}}}"#)
    };
    let held = opsreq::destdir::held_dest(&crate::jsondoc::parse(&line).unwrap()).unwrap();
    assert_eq!(held, Some(identity(&shown)));
    // Writing into the folder moves its times, never which directory it is.
    root.file("A/earlier", "x");
    let (tx, rx) = channel();
    let mut ops = opsdispatch::Ops::new(tx);
    let mut out = Vec::new();
    let (dest, ask) = (text(&shown), Default::default());
    let into = (dest.as_str(), held);
    opsdispatch::start_transfer_into(&mut out, &mut ops, "copy", vec![text(&source)], into, ask);
    while ops.jobs.unfinished() > 0 {
        let reply = rx.recv_timeout(Duration::from_secs(30)).unwrap();
        opsdispatch::report_op(&mut out, &mut ops, reply);
    }
    assert_eq!(
        std::fs::read_to_string(shown.join("source")).unwrap(),
        "payload"
    );
}

#[test]
fn outline_facts_stop_a_queued_paste_whose_folder_is_replaced_before_it_runs() {
    let root = TestDir::new("outline-queued");
    let source = root.file("source", "keep");
    let (shown, held, other) = replaced(&root, false);
    let (tx, rx) = channel();
    let checks = opsreq::TransferChecks {
        selection: None,
        destination: Some(crate::backend::menu_actions::Selected::opened(
            &text(&shown),
            held,
        )),
        collision: Default::default(),
    };
    let paths = vec![text(&source)];
    opsreq::run_transfer_checked(1, true, paths, shown, Default::default(), tx, checks);
    assert!(rx.iter().any(|message| matches!(
        message,
        opsreq::OpMsg::Item { ok: false, err, .. } if err == opsreq::destdir::DEST_REPLACED
    )));
    assert!(empty(&other));
    assert_eq!(std::fs::read_to_string(source).unwrap(), "keep");
}

#[test]
fn outline_ordered_preserves_gio_metadata_and_symlink_targets() {
    use crate::backend::listing::{GioMeta, GioTarget, Listing};
    const S_IFDIR: u32 = 0o040_000;
    const S_IFREG: u32 = 0o100_000;
    const S_IFLNK: u32 = 0o120_000;

    let mut listing = Listing::new();
    let mut add = |name: &str, is_dir: bool, is_link: bool, mode: u32, size: u64, target: &str| {
        let row = listing.push_entry(name, is_dir, is_link).unwrap();
        let off = listing.spans[row].off;
        listing.gio_meta.push(GioMeta {
            name_off: off,
            mode,
            size,
            mtime: size as i64,
        });
        if !target.is_empty() {
            listing.gio_targets.push(GioTarget {
                name_off: off,
                target: target.to_owned(),
            });
        }
    };
    add("sub", true, false, S_IFDIR, 0, "");
    add("sub/small.txt", false, false, S_IFREG, 10, "");
    add("sub/big.txt", false, false, S_IFREG, 900, "");
    add("sub/link", false, true, S_IFLNK, 40, "/remote/a");
    add("root_link", false, true, S_IFLNK, 200, "/remote/b");
    add("root_small.txt", false, false, S_IFREG, 5, "");
    listing.outline_open.insert(
        "sub".into(),
        super::Opened {
            writable: true,
            identity: None,
        },
    );

    let mime = Db::from_str("");
    let sort = r#"{"c":"sort","by":"size","desc":true,"foldersFirst":true}"#;
    super::ordered(&mut listing, Path::new("/gvfs"), &mime, sort, &Default::default()).unwrap();

    let rows: Vec<(&str, u64, &str)> = (0..listing.len())
        .map(|i| {
            (
                listing.name(i),
                listing.gio_for(i).expect("gio meta").size,
                listing.gio_target(listing.spans[i].off),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("sub", 0, ""),
            ("sub/big.txt", 900, ""),
            ("sub/link", 40, "/remote/a"),
            ("sub/small.txt", 10, ""),
            ("root_link", 200, "/remote/b"),
            ("root_small.txt", 5, ""),
        ]
    );
}

#[test]
fn issue_533_outline_sort_updates_and_clears_folder_size_across_transitions() {
    use crate::backend::dirsizeworker::Worker;
    use crate::backend::events::channel;
    use crate::backend::outline;
    use crate::backend::state::State;

    let (tx, _rx) = channel();
    let mut st = State::new(Worker::new(tx));
    let root = TestDir::new("outline-folder-size");
    root.dir("sub");
    st.base = root.path().to_path_buf();
    st.listing.push("sub", true);

    // Start in total size mode sorted by name (no folderSize field).
    st.outline.list(
        r#"{"c":"list","path":"/tmp/x","first":50,"by":"name","desc":false,"foldersFirst":true}"#,
    );
    // Transition size -> items on sort: folderSize:"items" must be propagated to outline::request.
    st.outline.sort(
        r#"{"c":"sort","by":"size","desc":true,"foldersFirst":true,"folderSize":"items"}"#,
    );
    let expanded = outline::request(&mut st, &[0], Some(0), true, None, 50).unwrap();
    assert_eq!(
        crate::json::field_str(&expanded, "folderSize").as_deref(),
        Some("items"),
        "outline expand must preserve folderSize:items after sort: {expanded}"
    );
    assert_eq!(crate::json::field_str(&expanded, "by").as_deref(), Some("size"));

    // Transition items -> size on sort (order_fields omits folderSize): stale folderSize must be cleared.
    st.outline
        .sort(r#"{"c":"sort","by":"size","desc":true,"foldersFirst":true}"#);
    let collapsed = outline::request(&mut st, &[0], Some(0), false, None, 50).unwrap();
    assert_eq!(
        crate::json::field_str(&collapsed, "folderSize"),
        None,
        "outline request must drop stale folderSize when returning to total size mode: {collapsed}"
    );
}
