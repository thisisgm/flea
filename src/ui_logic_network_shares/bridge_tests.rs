use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::ffi::OsStrExt;

#[test]
fn fuse_resolution_prefers_path_then_checks_distro_libexec() {
    let root = TestDir::new("gvfs-fuse");
    let bin = root.dir("profile/bin");
    let share = root.dir("profile/share");
    let invalid_share = root.dir("ignored/not-share");
    root.dir("ignored/libexec");
    root.script("ignored/libexec/gvfsd-fuse", "#!/bin/sh\n");
    let data = std::env::join_paths([invalid_share.as_path(), Path::new("relative/share"), &share])
        .unwrap();
    assert_eq!(
        xdg_libexec(&data).collect::<Vec<_>>(),
        [root.join("profile/libexec"), root.join("profile/lib")],
    );
    let root_path = "/session/runtime/gvfs";
    let argv = || fuse_argv_in("", root_path, Some(bin.as_os_str()), &data, []);
    let expected = |program: PathBuf| [program.into_os_string(), root_path.into(), "-f".into()];
    root.dir("profile/lib");
    let lib = root.script("profile/lib/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), expected(lib));
    root.dir("profile/libexec");
    let libexec = root.script("profile/libexec/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), expected(libexec));
    let path_daemon = root.script("profile/bin/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), expected(path_daemon));
}

#[test]
fn missing_fuse_daemon_keeps_the_bare_command() {
    let dir = "/session/runtime/gvfs";
    let missing = fuse_argv_in("", dir, None, OsStr::new(""), []);
    assert_eq!(missing, ["gvfsd-fuse", dir, "-f"].map(OsString::from));
}

#[test]
fn fuse_resolution_preserves_non_utf8_program_paths() {
    let root = TestDir::new("gvfs-fuse-bytes");
    let bin = root.dir("bin");
    root.script("bin/gvfsd-fuse", "#!/bin/sh\n");
    let raw_bin = root.path().join(OsStr::from_bytes(b"bin\xff"));
    std::fs::rename(bin, &raw_bin).unwrap();

    let dir = "/session/runtime/gvfs";
    let argv = fuse_argv_in("", dir, Some(raw_bin.as_os_str()), OsStr::new(""), []);
    assert_eq!(
        argv,
        [raw_bin.join(FUSE).into_os_string(), dir.into(), "-f".into()]
    );
}
