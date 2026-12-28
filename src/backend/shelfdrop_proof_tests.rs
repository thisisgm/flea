use super::*;
use crate::backend::{iomount, opsdispatch::do_newfile, opsreq::destdir::test_hook::after_check, testdir::TestDir};
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;
use std::time::Duration;

// A share at d/disk in the mount table alone, on the mount the test folder really is on.
fn share(d: &TestDir) -> impl Drop + use<> {
    let disk = d.dir("disk");
    let held = std::fs::File::open(&disk).unwrap();
    let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", held.as_raw_fd())).unwrap();
    let id: u32 = info.lines().find_map(|line| line.strip_prefix("mnt_id:")).unwrap().trim().parse().unwrap();
    let root = if id == 1 { 2 } else { 1 };
    iomount::test_hold_body(format!(
        "{root} 0 8:1 / / rw - ext4 /dev/vda rw\n{id} {root} 0:50 / {} rw - nfs4 nas:/export rw\n", disk.display(),
    ))
}

#[test]
fn r7_a_shelf_copy_reads_the_server_folder_it_was_proven_on() {
    let d = TestDir::new("shelf-proof");
    let _share = share(&d);
    for folder in ["disk/deep", "local/a"] {
        d.dir(folder);
    }
    let item = d.file("disk/deep/item", "server").to_string_lossy().into_owned();
    d.file("local/a/item", "local");
    let (dest, beside) = (d.dir("dst"), d.dir("local/b"));
    let shelf = Shelf::at(&d.join("state"));
    let token = shelf.drag_begin(false, std::slice::from_ref(&item), now_ms()).unwrap();
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (deep, saved, local) = (d.join("disk/deep"), d.join("disk/saved"), d.join("local/a"));
    after_check(&deep.clone(), 1, move || {
        std::fs::rename(&deep, saved).unwrap();
        symlink(local, deep).unwrap();
    });
    start_from(&mut Vec::new(), &mut ops, move || Ok(shelf), &token, dest.to_str().unwrap(), Ask::parse(r#"{"c":"transfer"}"#));
    let (made, mut tries) = (beside.join("fresh"), 0);
    while !made.exists() && tries < 200 {
        do_newfile(&mut Vec::new(), &mut ops, &beside.to_string_lossy(), "fresh", 11);
        std::thread::sleep(Duration::from_millis(10));
        tries += 1;
    }
    assert!(made.exists(), "an unrelated write beside the shelf copy");
    loop {
        if let OpMsg::TransferDone { ok, failed, .. } = rx.recv_timeout(Duration::from_secs(10)).expect("the drop ends") {
            assert_eq!((ok, failed), (1, 0));
            break;
        }
    }
    assert_eq!(std::fs::read_to_string(dest.join("item")).unwrap(), "server", "the copy followed the new link");
}
