use super::{mode_after, scan_in, scan_in_timeout};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

struct RunUser;
impl Drop for RunUser {
    fn drop(&mut self) {
        crate::backend::gvfsroot::set_test_run_user(None);
    }
}

#[test]
fn gvfs_network_gio_failure_reports_error_without_fuse_fallback() {
    let d = TestDir::new("scan-gvfs-no-fallback");
    let share = d.dir("1000/gvfs/smb-share:server=nas,share=lab/sub");
    d.file("1000/gvfs/smb-share:server=nas,share=lab/sub/fallback.txt", "x");
    let phone = d.dir("1000/gvfs/mtp:host=phone/sub");
    d.file("1000/gvfs/mtp:host=phone/sub/photo.jpg", "x");
    let failing = d.script(
        "gio",
        "#!/bin/sh\n[ \"$LANGUAGE\" = en ] && [ \"$LC_ALL\" = C.UTF-8 ] || { echo 'locale wrong' >&2; exit 2; }\necho 'gio: smb://nas/lab/sub: Permission denied' >&2\nexit 2\n",
    );
    crate::backend::gvfsroot::set_test_run_user(Some(d.path()));
    let _run_user = RunUser;
    let share_str = share.to_str().unwrap();
    let err = scan_in(share_str, false, None, failing.to_str().unwrap(), &|| None).unwrap_err();
    assert_eq!(err.where_, "scan");
    assert_eq!(err.path, share_str);
    assert_eq!(err.msg, "permission denied");
    assert_ne!(mode_after(share_str, &err), 0, "a server that refused has answered");
    let silent = crate::error::FleaError {
        msg: "operation timed out".into(),
        ..err
    };
    assert_eq!(mode_after(share_str, &silent), 0, "a silent server is not asked again");
    let (no_gio, _) =
        scan_in(share_str, false, None, "/nonexistent/gio", &|| None)
            .expect("without gio the mounted path is read");
    assert_eq!(no_gio.name(0), "fallback.txt");
    let (phone_listing, _) = scan_in(
        phone.to_str().unwrap(),
        false,
        None,
        failing.to_str().unwrap(),
        &|| None,
    )
    .expect("GVFS phone mount keeps its fallback");
    assert_eq!(phone_listing.len(), 1);
    assert_eq!(phone_listing.name(0), "photo.jpg");
}

#[test]
fn gvfs_parser_error_and_pre1970_or_undated_rows_keep_healthy_shares_opening() {
    let d = TestDir::new("scan-gvfs-parse-fallback");
    let share = d.dir("1000/gvfs/smb-share:server=nas,share=lab/sub");
    d.file("1000/gvfs/smb-share:server=nas,share=lab/sub/fallback.txt", "x");
    crate::backend::gvfsroot::set_test_run_user(Some(d.path()));
    let _run_user = RunUser;
    let share_str = share.to_str().unwrap();

    // Unreadable output after gio exits 0 falls back to the mounted path.
    let garbled = d.script("gio-garbled", "#!/bin/sh\necho 'not-a-gvfs-row'\n");
    let (listed, _) = scan_in(share_str, false, None, garbled.to_str().unwrap(), &|| None)
        .expect("parse failure after gio exit 0 falls back to mounted path");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed.name(0), "fallback.txt");

    // Pre-1970 unsigned mtime and undated WebDAV row open directly from gio.
    let valid = d.script(
        "gio-valid",
        "#!/bin/sh\nprintf '%s\\n' 'smb://nas/lab/sub/old.txt\t0\t(regular)\ttime::modified=18446744073393932416' 'dav://nas/lab/sub/nodate.txt\t4\t(regular)'\n",
    );
    let (listed, _) = scan_in(share_str, false, None, valid.to_str().unwrap(), &|| None)
        .expect("pre-1970 and undated rows open directly");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed.gio_meta[0].mtime, -315_619_200);
    assert_eq!(listed.gio_meta[1].mtime, 0);
}

#[test]
fn gvfs_error_classification_handles_timed_out_name_webdav_and_localized_stderr() {
    struct Guard {
        locked: std::path::PathBuf,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.locked, std::fs::Permissions::from_mode(0o755));
            crate::backend::gvfsroot::set_test_run_user(None);
        }
    }
    let d = TestDir::new("scan-gvfs-errors");
    let named_timeout = d.dir("1000/gvfs/smb-share:server=nas,share=lab/timed out");
    let webdav = d.dir("1000/gvfs/dav:host=nas,ssl=true/sub");
    let localized = d.dir("1000/gvfs/sftp:host=nas,user=gm/secret");
    let named_denied = d.dir("1000/gvfs/smb-share:server=nas,share=lab/Permission denied");
    std::fs::set_permissions(&localized, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _guard = Guard { locked: localized.clone() };
    crate::backend::gvfsroot::set_test_run_user(Some(d.path()));

    // A denied folder literally named "timed out" must report permission denied, never timed out.
    let denied_timeout_name = d.script(
        "gio-denied-name",
        "#!/bin/sh\necho 'gio: smb://nas/lab/timed out: Permission denied' >&2\nexit 2\n",
    );
    let err = scan_in(
        named_timeout.to_str().unwrap(),
        false,
        None,
        denied_timeout_name.to_str().unwrap(),
        &|| None,
    )
    .unwrap_err();
    assert_eq!(err.msg, "permission denied");
    assert_ne!(mode_after(named_timeout.to_str().unwrap(), &err), 0);

    // WebDAV HTTP Error: Forbidden reports permission denied.
    let forbidden = d.script(
        "gio-forbidden",
        "#!/bin/sh\necho 'gio: davs://nas/sub: HTTP Error: Forbidden' >&2\nexit 2\n",
    );
    let err = scan_in(
        webdav.to_str().unwrap(),
        false,
        None,
        forbidden.to_str().unwrap(),
        &|| None,
    )
    .unwrap_err();
    assert_eq!(err.msg, "permission denied");
    assert_ne!(mode_after(webdav.to_str().unwrap(), &err), 0);

    // Non-English stderr on a denied folder still classifies permission denied via bounded probe.
    if std::fs::read_dir(&localized).is_err() {
        let spanish = d.script(
            "gio-es",
            "#!/bin/sh\necho 'gio: sftp://nas/secret: Permiso denegado' >&2\nexit 2\n",
        );
        let err = scan_in(
            localized.to_str().unwrap(),
            false,
            None,
            spanish.to_str().unwrap(),
            &|| None,
        )
        .unwrap_err();
        assert_eq!(err.msg, "permission denied");
        assert_ne!(mode_after(localized.to_str().unwrap(), &err), 0);
    }

    // A folder literally named "Permission denied" with an unrelated error must not spoof permission denied.
    let host_down = d.script(
        "gio-host-down",
        "#!/bin/sh\necho 'gio: smb://nas/lab/Permission denied: Host is down' >&2\nexit 2\n",
    );
    let err = scan_in(
        named_denied.to_str().unwrap(),
        false,
        None,
        host_down.to_str().unwrap(),
        &|| None,
    )
    .unwrap_err();
    assert_eq!(err.msg, "could not list the folder");
    assert_eq!(mode_after(named_denied.to_str().unwrap(), &err), 0);

    // A real timeout on a folder named "Permission denied" reports timed out and never probes.
    let hanging = d.script("gio-hang", "#!/bin/sh\nsleep 30\n");
    let err = scan_in_timeout(
        named_denied.to_str().unwrap(),
        false,
        None,
        hanging.to_str().unwrap(),
        &|| None,
        std::time::Duration::from_millis(150),
    )
    .unwrap_err();
    assert_eq!(err.msg, "operation timed out");
    assert_eq!(mode_after(named_denied.to_str().unwrap(), &err), 0);
}

#[test]
fn gvfs_localized_probe_reads_first_entry_after_open_succeeds() {
    use super::{gvfs_error_message_with, probe_first_entry};
    use crate::backend::gvfslist::GioListError;
    use std::io::{Error, ErrorKind};
    use std::path::Path;

    let path = "/run/user/1000/gvfs/sftp:host=nas,user=gm/secret";
    let err = GioListError::Exited {
        status: "exit status: 2".to_string(),
        stderr: "gio: sftp://nas/secret: Permiso denegado\n".to_string(),
    };
    let mut read_called = false;
    let msg = gvfs_error_message_with(Path::new(path), path, &err, |_| {
        probe_first_entry(|| {
            Ok(std::iter::once_with(|| {
                read_called = true;
                Err::<(), _>(Error::from(ErrorKind::PermissionDenied))
            }))
        })
    });
    assert!(read_called, "probe must read the first entry, not only opendir");
    assert_eq!(msg, "permission denied");

    // Empty readable directory still returns None from probe and falls back to generic message.
    let empty = gvfs_error_message_with(Path::new(path), path, &err, |_| {
        probe_first_entry(|| Ok(std::iter::empty::<std::io::Result<()>>()))
    });
    assert_eq!(empty, "could not list the folder");

    // A timeout never invokes the probe.
    let mut probed = false;
    let timed = gvfs_error_message_with(Path::new(path), path, &GioListError::TimedOut, |_| {
        probed = true;
        Some(Error::from(ErrorKind::PermissionDenied))
    });
    assert!(!probed, "timeout must never probe gvfsd-fuse");
    assert_eq!(timed, "operation timed out");
}
