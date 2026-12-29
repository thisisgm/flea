// Drive the shipping backend with the same fault fixture in each isolated process.
use std::process::Command;

fn run(case: &str) {
    let output = Command::new("python3")
        .args([
            "-E",
            "-s",
            "-B",
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/forced_file_ops/run.py"),
            env!("CARGO_BIN_EXE_flea"),
            case,
        ])
        .output()
        .expect("start the forced file-operation test");
    assert!(
        output.status.success(),
        "{case}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn copy_write_failure() {
    run("copy_write_failure");
}

#[test]
fn copy_killed_in_tree() {
    run("copy_killed_in_tree");
}

#[test]
fn replace_killed_in_tree() {
    run("replace_killed_in_tree");
}

#[test]
fn move_rename_failure() {
    run("move_rename_failure");
}

#[test]
fn move_cross_device_failure() {
    run("move_cross_device_failure");
}

#[test]
fn move_rollback_keeps_newer_destination() {
    run("move_rollback_keeps_newer_destination");
}

#[test]
fn move_killed_in_tree() {
    run("move_killed_in_tree");
}

#[test]
fn rename_collision_and_partial_batch() {
    run("rename_collision_and_partial_batch");
}

#[test]
fn trash_metadata_failure() {
    run("trash_metadata_failure");
}

#[test]
fn trash_killed_in_batch() {
    run("trash_killed_in_batch");
}

#[test]
fn trash_delete_failure() {
    run("trash_delete_failure");
}

#[test]
fn undo_newer_copy_and_rename() {
    run("undo_newer_copy_and_rename");
}

#[test]
fn undo_copy_keeps_concurrent_replacement() {
    run("undo_copy_keeps_concurrent_replacement");
}

#[test]
fn undo_move_halfway_and_killed() {
    run("undo_move_halfway_and_killed");
}

#[test]
fn undo_trash_collision_and_denied() {
    run("undo_trash_collision_and_denied");
}

#[test]
fn undo_cross_device_enospc() {
    run("undo_cross_device_enospc");
}
