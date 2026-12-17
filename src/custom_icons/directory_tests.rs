use super::*;
use crate::backend::testdir::TestDir;
use std::fs;

#[test]
fn desktop_sections_and_unrelated_bytes_survive_edit_and_reset() {
    let body = "# header\r\n[Desktop Entry]\r\nName=Work\r\nIcon=old\r\nIcon=duplicate\r\n[Other]\r\nIcon=keep";
    let updated = edit_body(body, Some("folder-code"));
    assert_eq!(directory_value(&updated), Some("folder-code"));
    assert_eq!(
        edit_body(&updated, None),
        "# header\r\n[Desktop Entry]\r\nName=Work\r\n[Other]\r\nIcon=keep"
    );
    let dir = TestDir::new("custom-icon-directory");
    let path = dir.file(".directory", body);
    edit(dir.path(), Some("folder-code")).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), updated);
}

#[test]
fn desktop_relative_paths_and_gio_attributes_are_bounded_to_supported_icons() {
    let dir = TestDir::new("custom-icon-paths");
    let inside = dir.file("custom icon.png", "");
    let outside = TestDir::new("custom-icon-outside");
    std::os::unix::fs::symlink(outside.file("escape.svg", ""), dir.join("escape.svg")).unwrap();
    assert_eq!(
        normalize(dir.path(), "custom icon.png").as_deref(),
        inside.to_str()
    );
    assert_eq!(normalize(dir.path(), "escape.svg"), None);
    assert_eq!(normalize(dir.path(), "../other.png"), None);
    assert_eq!(normalize(dir.path(), "file://host/tmp/icon.png"), None);
    assert_eq!(
        gio_icon(dir.path(), "  metadata::custom-icon: file://localhost/tmp/My%20Icon.webp\n  metadata::custom-icon-name: star").as_deref(),
        Some("/tmp/My Icon.webp")
    );
    assert_eq!(
        gio_icon(
            dir.path(),
            "  metadata::custom-icon: https://invalid/icon\n  metadata::custom-icon-name: star"
        )
        .as_deref(),
        Some("star")
    );
}

#[test]
fn remote_and_gvfs_folders_are_skipped_before_open() {
    let mounts = probe::LocalMounts::parse(
        "1 0 8:1 / / rw - ext4 /dev/sda rw\n2 1 0:20 / /mnt/server rw - nfs4 server:/ rw",
    );
    for path in [
        "/mnt/server/work",
        "/run/user/1000/gvfs/sftp:host=server",
        "sftp://server/path",
    ] {
        assert!(mounts.for_path(Path::new(path)).is_none());
        assert!(local_folder(Path::new(path), &mounts).is_none());
    }
}

#[test]
fn a_folder_swapped_for_a_symlink_cannot_redirect_an_icon_edit() {
    let dir = TestDir::new("custom-icons-swap");
    let folder = dir.dir("Folder");
    let target = dir.dir("Other");
    let outside = target.join(".directory");
    std::fs::write(&outside, "[Desktop Entry]\nIcon=foreign\n").unwrap();
    std::fs::rename(&folder, dir.join("Original")).unwrap();
    std::os::unix::fs::symlink(target, &folder).unwrap();
    assert!(edit(&folder, Some("star")).is_err());
    assert_eq!(
        std::fs::read_to_string(outside).unwrap(),
        "[Desktop Entry]\nIcon=foreign\n"
    );
}

#[test]
fn a_concurrent_creation_or_edit_of_directory_metadata_is_preserved() {
    let root = TestDir::new("custom-icons-external-edit");
    let dir = directory_fd::open(root.path()).unwrap();
    for initial in [None, Some("[Desktop Entry]\nIcon=before\n")] {
        let dest = root.join(".directory");
        if let Some(initial) = initial {
            std::fs::write(&dest, initial).unwrap();
        }
        let original = directory_fd::read(&dir).unwrap();
        std::fs::write(&dest, "[Desktop Entry]\nIcon=foreign\n").unwrap();
        let error =
            directory_fd::replace(&dir, original, "[Desktop Entry]\nIcon=star\n").unwrap_err();
        assert!(error.to_string().contains(".directory changed"));
        assert_eq!(
            std::fs::read_to_string(dest).unwrap(),
            "[Desktop Entry]\nIcon=foreign\n"
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
    }
}

#[test]
fn directory_reads_refuse_symlinks_fifos_and_excess_bytes() {
    let root = TestDir::new("custom-icons-special-directory");
    let target = root.file("other.ini", "[Desktop Entry]\nIcon=star\n");
    let link = root.dir("link");
    std::os::unix::fs::symlink(target, link.join(".directory")).unwrap();
    assert!(directory_fd::read(&directory_fd::open(&link).unwrap()).is_err());

    let fifo = root.dir("fifo");
    crate::backend::fifotest::mkfifo(&fifo.join(".directory"));
    let fd = directory_fd::open(&fifo).unwrap();
    assert!(crate::backend::fifotest::within(
        "directory FIFO",
        move || directory_fd::read(&fd).is_err()
    ));

    let oversized = root.dir("oversized");
    std::fs::write(
        oversized.join(".directory"),
        vec![b'x'; directory_fd::LIMIT as usize + 1],
    )
    .unwrap();
    assert!(directory_fd::read(&directory_fd::open(&oversized).unwrap()).is_err());
}
