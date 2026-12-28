// A server mounted over a selected server item after the gate's answer: the folder around it stays the one that was compared.
use super::round2_tests::at_handoff;
use super::round5_tests::{real_mount_id, server_body};
use super::round7_tests::Server;
use super::writes_mounts_tests::{mode, tree};
use super::writes_tests::Beside;
use super::*;
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::{iomount, testdir::TestDir};
use std::os::unix::fs::{symlink, PermissionsExt as _};
use std::sync::Arc;

// Starts the write on an empty folder of the share, and has another server mounted on that folder before the worker looks.
fn on_item(write: &str, item: &str, covered: bool) {
    let server = Server::nfs();
    let (pick, id) = (server.d.dir(item), real_mount_id(&server.share));
    std::fs::set_permissions(&pick, std::fs::Permissions::from_mode(0o755)).unwrap();
    let kept = server_body(&server.share, id, "nfs4 nas:/old");
    let row = format!("{} {id} 0:51 / {} rw - nfs4 other:/export rw\n", id + 1, pick.display());
    let later = if covered { format!("{kept}{row}") } else { kept.clone() };
    // The server's own guard clears the table.
    std::mem::forget(iomount::test_hold_body(kept));
    let was = mount_table().unwrap();
    at_handoff(move || std::mem::forget(iomount::test_hold_body(later)));
    let before = tree(server.d.path());
    let mut beside = Beside::copy(&server.d.join("from/folder"), &server.d.join("dst"));
    // The request loop asks the server nothing.
    walk::set_forbid_probe(Some(server.share.clone()));
    let said = beside.start(write, &[&pick], &server.d.join("local/b"));
    walk::set_forbid_probe(None);
    let said = said + &beside.finish(None);
    let now = mount_table().unwrap();
    let still = |at: &Path| was.scope_enclosing(at).unwrap().is_still(now.scope_enclosing(at).unwrap());
    assert!(still(&server.share) && still(pick.parent().unwrap()), "{write} {item}: the folder's mount stays");
    assert_eq!(still(&pick), !covered, "{write} {item}");
    assert!(!said.contains("already running"), "{write} {item}: {said}");
    assert_eq!(said.contains("while another job runs"), covered, "{write} {item}: {said}");
    assert_eq!(beside.ops.journal.is_empty(), covered, "{write} {item}: {said}");
    if covered {
        assert_eq!((mode(&pick), tree(server.d.path())), (0o755, before), "{write} {item}: {said}");
    } else if write == "permissions" {
        assert_eq!(mode(&pick), 0o600, "{item}: {said}");
    }
}

#[test]
fn a_mode_stays_when_a_mount_covers_an_item_on_the_share() { on_item("permissions", "disk/pick", true); }

#[test]
fn a_mode_stays_when_a_mount_covers_an_item_in_a_server_folder() { on_item("permissions", "disk/deep/pick", true); }

#[test]
fn no_write_uses_an_item_that_a_mount_covers() {
    for write in ["trash", "duplicate", "link"] {
        for item in ["disk/pick", "disk/deep/pick"] {
            on_item(write, item, true);
        }
    }
}

#[test]
fn a_write_lands_while_no_mount_covers_its_item() {
    for write in ["permissions", "duplicate", "link"] {
        for item in ["disk/pick", "disk/deep/pick"] {
            on_item(write, item, false);
        }
    }
}

#[test]
fn an_item_opened_through_a_mount_that_covers_it_is_another_one() {
    let has = |item: &Path| {
        let folder = |at: &Path| DestDir::recorded(at).ok().map(Arc::new);
        Stand::default().has(item, &item.symlink_metadata().unwrap(), 1, folder)
    };
    // Every Linux system mounts something at /proc, which stands for a mount that came after the last look at the table.
    assert!(!has(Path::new("/proc")), "an item under a mount of its own");
    let d = TestDir::new("opscope-writes-covered");
    let (folder, file, link) = (d.dir("folder"), d.file("file", "data"), d.join("link"));
    symlink(&file, &link).unwrap();
    for item in [folder, file, link] {
        assert!(has(&item), "{} is on its folder's mount", item.display());
    }
}
