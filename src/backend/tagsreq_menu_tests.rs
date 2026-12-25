//! A replacement after validation must never receive the captured file's tags.
use super::*;
use crate::backend::{menu_actions::Selected, testdir::TestDir};
use std::os::unix::fs::PermissionsExt;

fn replace_after_validation(path: &Path) {
    std::fs::rename(path, path.with_file_name("original.txt")).unwrap();
    std::fs::write(path, "replacement").unwrap();
    super::super::tags::write_names(path, &["Blue".into()]).unwrap();
}

fn replace_middle_after_validation(first: &Path) {
    let target = first.with_file_name("file-0010.txt");
    std::fs::rename(&target, first.with_file_name("moved-0010.txt")).unwrap();
    std::fs::write(&target, "replacement").unwrap();
    super::super::tags::write_names(&target, &["Blue".into()]).unwrap();
}

#[test]
fn ey379_tag_write_keeps_the_validated_inode_when_its_path_is_replaced() {
    let _guard = super::super::tags::SEAM
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let d = TestDir::new("menu-tags-swap");
    let path = d.file("selected.txt", "original");
    let selected = Selected::inspect(&path.to_string_lossy()).unwrap();
    let mut ops = tests::ops();
    let mut out = Vec::new();
    MENU_SWAP_HOOK.with(|slot| slot.set(Some(replace_after_validation)));
    apply_targets(
        &mut out,
        &mut ops,
        d.path(),
        vec![path.to_string_lossy().into_owned()],
        "add",
        "Red",
        Some(vec![selected]),
    );
    MENU_SWAP_HOOK.with(|slot| slot.set(None));
    assert_eq!(
        super::super::tags::read(&path).unwrap(),
        ["Blue"],
        "replacement stays untouched"
    );
    assert_eq!(
        super::super::tags::read(&d.join("original.txt")).unwrap(),
        ["Red"],
        "only the captured inode receives the tag"
    );
}

#[test]
fn ey379_bulk_listing_tags_keep_working_below_the_selection_descriptor_count() {
    const CHILD: &str = "FLEA_TAG_BULK_FD_CHILD";
    const FD_CAP: usize = 64;
    const FILES: usize = 1100;
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new("/bin/bash")
            .args(["-c", "ulimit -n \"$3\" || exit $?; exec \"$1\" --exact \"$2\" --test-threads=1", "tag-fd-proof"])
            .arg(std::env::current_exe().unwrap())
            .arg("backend::tagsreq::menu_tests::ey379_bulk_listing_tags_keep_working_below_the_selection_descriptor_count")
            .arg(FD_CAP.to_string())
            .env(CHILD, "1")
            .status().unwrap();
        assert!(status.success());
        return;
    }
    let d = TestDir::new("tag-bulk-descriptors");
    let mut state = tests::state_for(d.path());
    for index in 0..FILES {
        let name = format!("file-{index:04}.txt");
        d.file(&name, "body");
        state.listing.push(&name, false);
    }
    let mut ops = tests::ops();
    let mut out = Vec::new();
    apply_tags(
        &mut out,
        &mut ops,
        &state,
        (0..FILES).collect(),
        "add",
        "Red",
    );
    assert_eq!(
        String::from_utf8(out).unwrap(),
        settagged_line(FILES, "add") + "\n"
    );
    assert_eq!(ops.journal.len(), 1);
    assert_eq!(
        super::super::tags::read(&d.join("file-1099.txt")).unwrap(),
        ["Red"]
    );
}

#[test]
fn menu_settags_keeps_working_below_the_selection_descriptor_count() {
    const CHILD: &str = "FLEA_MENU_TAG_FD_CHILD";
    const FD_CAP: usize = 64;
    const FILES: usize = 250;
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new("/bin/bash")
            .args(["-c", "ulimit -n \"$3\" || exit $?; exec \"$1\" --exact \"$2\" --test-threads=1", "menu-tag-fd-proof"])
            .arg(std::env::current_exe().unwrap())
            .arg("backend::tagsreq::menu_tests::menu_settags_keeps_working_below_the_selection_descriptor_count")
            .arg(FD_CAP.to_string())
            .env(CHILD, "1")
            .status().unwrap();
        assert!(status.success());
        return;
    }
    let d = TestDir::new("menu-tag-bulk-descriptors");
    let mut paths = Vec::with_capacity(FILES);
    let mut selected = Vec::with_capacity(FILES);
    for index in 0..FILES {
        let path = d.file(&format!("file-{index:04}.txt"), "body");
        let text = path.to_string_lossy().into_owned();
        selected.push(Selected::inspect(&text).unwrap());
        paths.push(text);
    }
    let mut ops = tests::ops();
    let mut out = Vec::new();
    apply_targets(&mut out, &mut ops, d.path(), paths.clone(), "add", "Red", Some(selected.clone()));
    assert_eq!(String::from_utf8(out).unwrap(), settagged_line(FILES, "add") + "\n");
    assert_eq!(ops.journal.len(), 1);
    assert_eq!(super::super::tags::read(&d.join("file-0000.txt")).unwrap(), ["Red"]);
    assert_eq!(super::super::tags::read(&d.join("file-0249.txt")).unwrap(), ["Red"]);

    let mut out = Vec::new();
    apply_targets(&mut out, &mut ops, d.path(), paths, "clear", "", Some(selected));
    assert_eq!(String::from_utf8(out).unwrap(), settagged_line(FILES, "clear") + "\n");
    assert!(super::super::tags::read(&d.join("file-0249.txt")).unwrap().is_empty());
}

#[test]
fn menu_settags_refuses_replacement_after_capture_and_rolls_back_above_held_pin_cap() {
    let _guard = super::super::tags::SEAM
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let d = TestDir::new("menu-tags-reopen-swap");
    let count = targets::HELD_PIN_CAP + 4;
    let mut paths = Vec::with_capacity(count);
    let mut selected = Vec::with_capacity(count);
    for index in 0..count {
        let path = d.file(&format!("file-{index:04}.txt"), "original");
        if index == 0 {
            super::super::tags::write_names(&path, &["Green".into()]).unwrap();
        }
        let text = path.to_string_lossy().into_owned();
        selected.push(Selected::inspect(&text).unwrap());
        paths.push(text);
    }
    let mut ops = tests::ops();
    let mut out = Vec::new();
    MENU_SWAP_HOOK.with(|slot| slot.set(Some(replace_middle_after_validation)));
    apply_targets(&mut out, &mut ops, d.path(), paths, "add", "Red", Some(selected));
    MENU_SWAP_HOOK.with(|slot| slot.set(None));
    let line = String::from_utf8(out).unwrap();
    assert!(line.contains("Selected item changed; reopen the menu."), "{line}");
    assert_eq!(ops.journal.len(), 0);
    assert_eq!(super::super::tags::read(&d.join("file-0000.txt")).unwrap(), ["Green"]);
    assert!(super::super::tags::read(&d.join("file-0009.txt")).unwrap().is_empty());
    assert_eq!(super::super::tags::read(&d.join("file-0010.txt")).unwrap(), ["Blue"]);
    assert!(super::super::tags::read(&d.join("moved-0010.txt")).unwrap().is_empty());
}

#[test]
fn menu_settags_rolls_back_read_only_failure_above_held_pin_cap() {
    let _guard = super::super::tags::SEAM
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let d = TestDir::new("menu-tags-reopen-readonly");
    let count = targets::HELD_PIN_CAP + 4;
    let mut paths = Vec::with_capacity(count);
    let mut selected = Vec::with_capacity(count);
    for index in 0..count {
        let path = d.file(&format!("file-{index:04}.txt"), "body");
        if index == 0 {
            super::super::tags::write_names(&path, &["Blue".into()]).unwrap();
        } else if index == 1 {
            super::super::tags::write_names(&path, &["Red".into()]).unwrap();
        } else if index == 10 {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        }
        let text = path.to_string_lossy().into_owned();
        selected.push(Selected::inspect(&text).unwrap());
        paths.push(text);
    }
    let mut ops = tests::ops();
    let mut out = Vec::new();
    apply_targets(&mut out, &mut ops, d.path(), paths, "add", "Red", Some(selected));
    let _ = std::fs::set_permissions(d.join("file-0010.txt"), std::fs::Permissions::from_mode(0o644));
    let line = String::from_utf8(out).unwrap();
    assert!(line.contains(r#""where":"settags""#), "{line}");
    assert_eq!(ops.journal.len(), 0);
    assert_eq!(super::super::tags::read(&d.join("file-0000.txt")).unwrap(), ["Blue"]);
    assert_eq!(super::super::tags::read(&d.join("file-0001.txt")).unwrap(), ["Red"]);
    assert!(super::super::tags::read(&d.join("file-0009.txt")).unwrap().is_empty());
}

fn rename_first_after_first_write(idx: usize, path: &Path) {
    if idx == 0 {
        std::fs::rename(path, path.with_file_name("renamed-0000.txt")).unwrap();
    }
}

#[test]
fn menu_settags_reports_failed_rollback_and_preserves_undo_when_tagged_file_is_renamed_above_cap() {
    let _guard = super::super::tags::SEAM
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let d = TestDir::new("menu-tags-rollback-renamed");
    let count = targets::HELD_PIN_CAP + 4;
    let mut paths = Vec::with_capacity(count);
    let mut selected = Vec::with_capacity(count);
    for index in 0..count {
        let path = d.file(&format!("file-{index:04}.txt"), "body");
        if index == 0 {
            super::super::tags::write_names(&path, &["Green".into()]).unwrap();
        } else if index == 10 {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        }
        let text = path.to_string_lossy().into_owned();
        selected.push(Selected::inspect(&text).unwrap());
        paths.push(text);
    }
    let mut ops = tests::ops();
    let mut out = Vec::new();
    targets::AFTER_WRITE_HOOK.with(|slot| slot.set(Some(rename_first_after_first_write)));
    apply_targets(&mut out, &mut ops, d.path(), paths, "add", "Red", Some(selected));
    targets::AFTER_WRITE_HOOK.with(|slot| slot.set(None));
    let _ = std::fs::set_permissions(d.join("file-0010.txt"), std::fs::Permissions::from_mode(0o644));

    let line = String::from_utf8(out).unwrap();
    assert!(line.contains(r#""where":"settags""#), "{line}");
    assert!(line.contains("rollback failed for 1 item"), "must report failed restore: {line}");
    assert!(line.contains("file-0000.txt"), "must name the unrestored file: {line}");
    assert!(super::super::tags::read(&d.join("file-0001.txt")).unwrap().is_empty(), "other written files rolled back");
    assert!(super::super::tags::read(&d.join("file-0009.txt")).unwrap().is_empty(), "other written files rolled back");
    assert_eq!(super::super::tags::read(&d.join("renamed-0000.txt")).unwrap(), ["Green", "Red"]);
    assert_eq!(ops.journal.len(), 1, "unrestored change stays recorded for undo recovery");

    // Moving the renamed file back lets the preserved undo entry restore its original tags.
    std::fs::rename(d.join("renamed-0000.txt"), d.join("file-0000.txt")).unwrap();
    assert_eq!(ops.journal.undo().expect("undo restores the unrestored item"), "settags");
    assert_eq!(super::super::tags::read(&d.join("file-0000.txt")).unwrap(), ["Green"]);
}
