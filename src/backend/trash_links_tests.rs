// Deterministic link-walk count and edge-case tests for batched Trash.
use super::*;
use crate::backend::hometrash::{set_test_trash_root, tests::gio_like};
use crate::backend::iomount;
use crate::backend::mountinfo;
use crate::backend::opsdispatch::opscope;
use crate::backend::testdir::TestDir;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::rc::Rc;

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        set_test_trash_root(None);
        STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn counted_gio(d: &TestDir, xdg: &Path) -> (Cleanup, Rc<RefCell<Vec<String>>>) {
    set_test_trash_root(Some(xdg.join("Trash")));
    let calls = Rc::new(RefCell::new(Vec::new()));
    let (seen, can, held) = (Rc::clone(&calls), d.dir("can"), xdg.to_path_buf());
    STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |args: &[&str]| {
            seen.borrow_mut().push(args.join(" "));
            Some(gio_like(&can, &held, args))
        }));
    });
    (Cleanup, calls)
}

fn remote_table(remote: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:45 / {} rw - fuse.sshfs h:/s rw\n",
        remote.display()
    )
}

#[test]
fn trash_100_files_in_one_folder_walks_parent_links_once() {
    let d = TestDir::new("trash-100-link-walks");
    let xdg = d.dir("xdg");
    let batch = d.dir("batch");
    let paths: Vec<PathBuf> = (0..100)
        .map(|i| d.file(&format!("batch/f{i:03}.txt"), "body"))
        .collect();
    let (_clean, calls) = counted_gio(&d, &xdg);
    let _body = iomount::test_hold_body(remote_table(Path::new("/mnt/nas")));

    mountinfo::test_reset_link_reads();
    let _scope = opscope::trash_scope(&paths).expect("trash scope");
    let scope_reads = mountinfo::test_link_reads().len();
    assert!(
        scope_reads <= 30,
        "trash_scope for 100 files in one folder must walk parent once, got {scope_reads}"
    );

    mountinfo::test_reset_link_reads();
    let (ok, failed, reason) = trash_checked(&paths, None).expect("trash batch");
    let trash_reads = mountinfo::test_link_reads().len();
    assert_eq!((ok.len(), failed, reason.as_str()), (100, 0, ""));
    assert!(
        calls.borrow().is_empty(),
        "home Trash direct path spawns no gio"
    );
    assert!(
        trash_reads <= 30,
        "trash for 100 files in one folder must walk parent once, got {trash_reads}"
    );
    assert!(batch.read_dir().unwrap().next().is_none());
    for entry in &ok {
        restore(entry).expect("restore trashed file");
    }
    assert!(paths.iter().all(|p| p.is_file()));
}

#[test]
fn trash_preserves_links_mountpoints_loops_cut_server_and_non_utf8() {
    let d = TestDir::new("trash-links-edge-cases");
    let xdg = d.dir("xdg");
    let remote = d.dir("remote");
    let remote_sub = d.dir("remote/sub");
    let _remote_file = d.file("remote/sub/inside.txt", "r");
    let local = d.dir("local");
    let plain = d.file("local/plain.txt", "hello");
    let target_dir = d.dir("local/target_dir");
    d.file("local/target_dir/child.txt", "c");
    let link_file = local.join("link_file");
    symlink(&plain, &link_file).unwrap();
    let link_dir = local.join("link_dir");
    symlink(&target_dir, &link_dir).unwrap();
    let link_chain = local.join("link_chain");
    symlink(&link_file, &link_chain).unwrap();
    let loop_a = local.join("loop_a");
    let loop_b = local.join("loop_b");
    symlink(&loop_b, &loop_a).unwrap();
    symlink(&loop_a, &loop_b).unwrap();
    let non_utf8 = local.join(OsStr::from_bytes(b"raw-\xff-name.txt"));
    std::fs::write(&non_utf8, b"bytes").unwrap();
    let link_to_remote = local.join("link_to_remote");
    symlink(&remote_sub, &link_to_remote).unwrap();

    let (_clean, calls) = counted_gio(&d, &xdg);
    let _body = iomount::test_hold_body(remote_table(&remote));
    let _stuck = iomount::test_hold_stuck(remote.clone());

    let local_batch = vec![
        plain,
        link_file.clone(),
        link_dir,
        link_chain.clone(),
        loop_a.clone(),
        loop_b.clone(),
        non_utf8.clone(),
    ];
    let (ok, failed, reason) = trash_checked(&local_batch, None).expect("local edge batch");
    assert_eq!(
        (ok.len(), failed, reason.as_str()),
        (local_batch.len(), 0, "")
    );
    assert!(
        calls.borrow().is_empty(),
        "local edge batch uses home Trash directly"
    );
    for entry in &ok {
        restore(entry).expect("restore local edge item");
    }
    assert_eq!(std::fs::read(&non_utf8).unwrap(), b"bytes");
    assert_eq!(std::fs::read_link(&link_chain).unwrap(), link_file);
    assert_eq!(std::fs::read_link(&loop_a).unwrap(), loop_b);
    assert_eq!(
        std::fs::read_to_string(target_dir.join("child.txt")).unwrap(),
        "c"
    );

    // Selected symlink to a cut server: treated as remote (gio fallback, never reading inside remote).
    mountinfo::test_reset_link_reads();
    let (ok, failed, _) =
        trash_checked(std::slice::from_ref(&link_to_remote), None).expect("remote link trash");
    assert_eq!((ok.len(), failed), (1, 0));
    assert!(
        !calls.borrow().is_empty(),
        "symlink to remote mount keeps gio fallback"
    );
    assert!(mountinfo::test_link_reads()
        .iter()
        .all(|p| !p.starts_with(&remote)));
    restore(&ok[0]).expect("restore symlink to remote");
    assert_eq!(std::fs::read_link(&link_to_remote).unwrap(), remote_sub);
}
