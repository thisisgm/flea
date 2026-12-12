use super::*;
use crate::backend::testdir::TestDir;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;

#[test]
fn packaged_helpers_use_the_system_library_directories() {
    assert_eq!(
        helper_program_for(None, None, "flea-no-such-helper"),
        Path::new("/usr/lib/flea/flea-no-such-helper")
    );
    assert_eq!(
        system_helper_dirs(),
        [Path::new("/usr/lib/flea"), Path::new("/usr/libexec/flea")]
    );
}

#[test]
fn paths_follow_the_launcher_and_current_links_into_the_same_version() -> io::Result<()> {
    let root = TestDir::new("install-paths");
    let version = root.join("share/flea/versions/0.4.4");
    let bin = version.join("bin");
    fs::create_dir_all(&bin)?;
    fs::write(bin.join("flea"), "")?;
    fs::write(bin.join("flea-gui"), "")?;
    fs::create_dir(root.join("bin"))?;
    symlink("versions/0.4.4", root.join("share/flea/current"))?;
    let launcher = root.join("bin/flea");
    symlink("../share/flea/current/bin/flea", &launcher)?;

    for (sub, entry) in [
        ("ui", "boot/shell.qml"),
        ("i18n", "en/flea.json"),
        ("shelf", "manifest.json"),
    ] {
        let directory = version.join("share/flea").join(sub);
        let file = directory.join(entry);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(file, "")?;
        assert_eq!(
            install_share_dir_from(&launcher, sub).as_deref(),
            Some(directory.as_path())
        );
    }

    let helper_dir = version.join("lib/flea");
    fs::create_dir_all(&helper_dir)?;
    for name in ["flea-udisks", "flea-mpris", "flea-gio-auth"] {
        let helper = helper_dir.join(name);
        crate::executable_file::write(&helper, b"#!/bin/sh\nexit 0\n", 0o700)?;
        for exe in [&launcher, &bin.join("flea-gui")] {
            assert_eq!(install_lib_helper_from(exe, name), Some(helper.clone()));
        }
    }
    fs::create_dir(helper_dir.join("directory"))?;
    assert_eq!(install_lib_helper_from(&launcher, "directory"), None);
    assert_eq!(install_lib_helper_from(&launcher, "missing"), None);
    assert_eq!(
        install_lib_helper_from(&root.join("missing/flea"), "flea-mpris"),
        None
    );
    fs::write(version.join("share/flea/not-a-directory"), "")?;
    assert_eq!(install_share_dir_from(&launcher, "not-a-directory"), None);
    assert_eq!(install_share_dir_from(&launcher, "missing"), None);
    Ok(())
}

#[test]
fn helpers_try_each_executable_location_in_order() -> io::Result<()> {
    let root = TestDir::new("helper-order");
    let name = "flea-mpris";
    let bin = root.dir("prefix/bin");
    let exe = bin.join("flea-gui");
    fs::write(&exe, "")?;
    let paths = [
        root.dir("prefix/lib/flea"),
        root.dir("prefix/libexec/flea"),
        root.dir("prefix/bin/tools"),
        root.dir("usr/lib/flea"),
        root.dir("usr/libexec/flea"),
    ];
    let resolve = |manual| helper_program_with(Some(&exe), manual, name, [&paths[3], &paths[4]]);
    for dir in &paths {
        crate::executable_file::write(&dir.join(name), b"#!/bin/sh\nexit 0\n", 0o700)?;
    }
    assert_eq!(resolve(Some(OsStr::new("/manual"))), Path::new("/manual"));
    for dir in &paths {
        let helper = dir.join(name);
        assert_eq!(resolve(Some(OsStr::new(""))), helper);
        // Leave non-executable files behind to check that they cannot mask the next helper.
        fs::set_permissions(helper, fs::Permissions::from_mode(0o600))?;
    }
    assert_eq!(resolve(None), paths[3].join(name));
    Ok(())
}
