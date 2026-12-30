use super::*;
use crate::backend::testdir::TestDir;
use flea::ui_logic_plugin_settings::emblems::Emblem;
use std::ffi::CString;

fn set_sync_status(path: &Path, value: &[u8]) -> Result<(), i32> {
    let cpath = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: cpath and ATTR are NUL-terminated CStrings whose backing storage lives across the
    // call, and value points to value.len() readable bytes.
    let rc = unsafe {
        libc::lsetxattr(
            cpath.as_ptr(),
            ATTR.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(errno())
    }
}

#[test]
fn reads_user_sync_status_xattr_and_handles_absent_and_procfs() {
    assert_eq!(ATTR_NAME, "user.sync.status");
    let dir = TestDir::new("sync-emblems");
    let file = dir.file("report.pdf", "hello");
    assert_eq!(read_pair(&file), Ok([None, None]));

    if set_sync_status(&file, b"synced,shared").is_ok() {
        assert_eq!(
            read_pair(&file),
            Ok([Some(Emblem::Synced), Some(Emblem::Shared)])
        );
        set_sync_status(&file, b"unknown,conflict,locked").unwrap();
        assert_eq!(
            read_pair(&file),
            Ok([Some(Emblem::Conflict), Some(Emblem::Locked)])
        );
    }

    assert_eq!(read_pair(Path::new("/proc/self/stat")), Err(ENOTSUP));
}

// Main read these on the loop, so a server that went silent after its stat held every other folder.
#[test]
fn tags_on_a_silent_server_are_left_out_and_on_an_answering_one_are_the_disks() {
    let dir = TestDir::new("sync-emblems-served");
    let share = dir.dir("share");
    let file = dir.file("share/report.pdf", "report");
    let local = dir.file("local.pdf", "local");
    if set_sync_status(&file, b"synced").is_err() || set_sync_status(&local, b"synced").is_err() {
        return;
    }
    let mut listing = Listing::new();
    listing.push("share/report.pdf", false);
    listing.push("local.pdf", false);
    let row = |dev| Meta { mode: 0o100644, dev, ..Meta::default() };
    let metas = [row(45), row(1)];
    let body = format!("1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n", share.display());
    let _body = crate::backend::iomount::test_hold_body(body);
    let mut disk = String::new();
    append_marks(&mut disk, &file, 45, &mut Vec::new());
    assert!(disk.contains("synced"));
    let answered = served(dir.path(), &listing, 0, &metas);
    assert_eq!(answered.len(), 1, "only the server's row is read ahead");
    assert_eq!(answered.get(&0), Some(&disk));
    let hold = crate::backend::tagreadprobe::Hold::new(share);
    let silent = served(dir.path(), &listing, 0, &metas);
    assert_eq!(silent.len(), 1);
    assert_eq!(silent.get(&0).map(String::as_str), Some(""));
    assert_eq!(hold.reads(), 1);
}
