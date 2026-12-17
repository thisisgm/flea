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
    let root = TestDir::new("custom-icons-mount-guard");
    let local = root.dir("local");
    fs::create_dir(local.join("work")).unwrap();
    let remote = root.join("remote");
    std::os::unix::fs::symlink(&local, &remote).unwrap();
    let mounts = |kind| {
        probe::LocalMounts::parse(&format!(
            "1 0 0:1 / / rw - overlay overlay rw\n2 1 0:2 / {} rw - {kind} test rw",
            remote.display()
        ))
    };

    let overlay = mounts("tmpfs");
    let folder = remote.join("work");
    assert_eq!(
        local_folder(&folder, &overlay).unwrap().1,
        local.join("work")
    );
    assert!(local_folder(&folder, &mounts("nfs4")).is_none());
    for path in ["/run/user/1000/gvfs/sftp:host=server", "sftp://server/path"] {
        assert!(overlay.for_path(Path::new(path)).is_none());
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

#[test]
fn a_replacement_after_the_precheck_is_restored_by_exchange() {
    use directory_fd::{with_publication_hook, Exchange};
    let root = TestDir::new("custom-icons-exchange");
    let dest = root.file(".directory", "[Desktop Entry]\nIcon=before\n");
    let competing = root.file("competing", "[Desktop Entry]\nIcon=foreign\n");
    let target = dest.clone();
    let error = with_publication_hook(
        move |phase| {
            if phase == Exchange::Before {
                fs::rename(&competing, &target).unwrap();
            }
        },
        || edit(root.path(), Some("star")),
    )
    .unwrap_err();
    assert!(error.to_string().contains(".directory changed"));
    assert_eq!(
        fs::read_to_string(dest).unwrap(),
        "[Desktop Entry]\nIcon=foreign\n"
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn a_third_writer_keeps_the_destination_and_the_displaced_edit() {
    use directory_fd::{with_publication_hook, Exchange};
    let root = TestDir::new("custom-icons-third-writer");
    let dest = root.file(".directory", "[Desktop Entry]\nIcon=before\n");
    let competing = root.file("competing", "[Desktop Entry]\nIcon=foreign\n");
    let newest = root.file("newest", "[Desktop Entry]\nIcon=latest\n");
    let target = dest.clone();
    let error = with_publication_hook(
        move |phase| {
            let source = match phase {
                Exchange::Before => &competing,
                Exchange::After => &newest,
            };
            fs::rename(source, &target).unwrap();
        },
        || edit(root.path(), Some("star")),
    )
    .unwrap_err();
    assert_eq!(
        fs::read_to_string(dest).unwrap(),
        "[Desktop Entry]\nIcon=latest\n"
    );
    let error = error.to_string();
    let (conflict, backup) = error.split_once("; displaced entry retained at ").unwrap();
    assert!(conflict.contains(".directory changed"));
    assert_eq!(
        fs::read_to_string(root.join(backup)).unwrap(),
        "[Desktop Entry]\nIcon=foreign\n"
    );
}

#[test]
fn a_timed_out_icon_probe_only_quarantines_that_folder_and_operation() {
    let root = TestDir::new("custom-icons-probe-isolation");
    let slow = root.dir("slow");
    let sibling = root.dir("sibling");
    fs::write(sibling.join(".directory"), "[Desktop Entry]\nIcon=star\n").unwrap();
    let (release, hold) = std::sync::mpsc::channel();
    assert_eq!(
        probe::bounded::<()>(&slow, probe::Probe::Icon, move |_, _| {
            let _ = hold.recv();
            Some(())
        }),
        None
    );
    assert_eq!(
        probe::bounded(&slow, probe::Probe::Icon, |_, _| Some(())),
        None
    );
    assert_eq!(folder_icon(&sibling).as_deref(), Some("star"));
    assert!(can_edit_directory(&slow));
    assert!(can_edit_directory(&sibling));
    release.send(()).unwrap();
}

#[test]
fn an_in_place_equal_length_same_mtime_edit_triggers_conflict_and_rollback() {
    use directory_fd::{with_publication_hook, Exchange};
    let root = TestDir::new("custom-icons-inplace-race");
    let config = root.dir("config");
    let folder = root.dir("folder");
    let dest = folder.join(".directory");
    fs::write(&dest, "[Desktop Entry]\nIcon=star\nComment=aaa\n").unwrap();
    let original_mtime = fs::metadata(&dest).unwrap().modified().unwrap();
    let target = dest.clone();
    let error = with_publication_hook(
        move |phase| {
            if phase == Exchange::Before {
                let mut file = fs::OpenOptions::new().write(true).open(&target).unwrap();
                std::io::Write::write_all(&mut file, b"[Desktop Entry]\nIcon=star\nComment=bbb\n")
                    .unwrap();
                file.set_modified(original_mtime).unwrap();
            }
        },
        || {
            crate::custom_icons::overrides::save(
                &config,
                folder.to_str().unwrap(),
                Some("moon"),
                true,
            )
        },
    )
    .unwrap_err();
    assert!(error.contains(".directory changed"));
    assert_eq!(
        fs::read_to_string(&dest).unwrap(),
        "[Desktop Entry]\nIcon=star\nComment=bbb\n"
    );
    assert!(crate::custom_icons::overrides::load_overrides(&config)
        .unwrap()
        .is_empty());
}

#[test]
fn unsupported_atomic_rename_refuses_update_and_rolls_back_override() {
    let dir = TestDir::new("custom-icons-unsupported-rename");
    let config = dir.path().join("config");
    let existing = dir.path().join("existing");
    let fresh = dir.path().join("fresh");
    fs::create_dir(&existing).unwrap();
    fs::create_dir(&fresh).unwrap();
    let dest = existing.join(".directory");
    fs::write(&dest, "[Desktop Entry]\nIcon=star\nComment=keep\n").unwrap();

    for folder in [&existing, &fresh] {
        let error = super::directory_fd::with_unsupported_rename(|| {
            crate::custom_icons::overrides::save(
                &config,
                folder.to_str().unwrap(),
                Some("moon"),
                true,
            )
        })
        .unwrap_err();
        assert!(error.contains("does not support safe .directory updates"));
        let entries: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        if folder == &existing {
            assert_eq!(entries, vec![".directory"]);
        } else {
            assert!(entries.is_empty());
        }
    }
    assert_eq!(
        fs::read_to_string(&dest).unwrap(),
        "[Desktop Entry]\nIcon=star\nComment=keep\n"
    );
    assert!(crate::custom_icons::overrides::load_overrides(&config)
        .unwrap()
        .is_empty());
}
