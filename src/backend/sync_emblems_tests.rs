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
