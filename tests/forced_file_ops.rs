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

#[test]
fn undo_unsupported_claim() {
    run("undo_unsupported_claim");
}

#[test]
fn undo_invalid_claim() {
    run("undo_invalid_claim");
}

#[test]
fn undo_full_claim() {
    run("undo_full_claim");
}

#[test]
fn undo_public_claim_modes() {
    run("undo_public_claim_modes");
}

#[test]
fn undo_shared_claim_batch() {
    run("undo_shared_claim_batch");
}

#[test]
fn move_batch_rollback_replacement() {
    run("move_batch_rollback_replacement");
}

#[test]
fn move_batch_source_replacement() {
    run("move_batch_source_replacement");
}

#[test]
fn move_batch_journal_replacement() {
    run("move_batch_journal_replacement");
}

#[test]
fn undo_folder_keeps_replacement() {
    run("undo_folder_keeps_replacement");
}

#[test]
fn undo_copy_retry_eio() {
    run("undo_copy_retry_eio");
}

#[test]
fn undo_copy_killed_after_claim() {
    run("undo_copy_killed_after_claim");
}

#[test]
fn undo_reuses_claim_batch() {
    run("undo_reuses_claim_batch");
}

#[test]
fn undo_move_folder_keeps_replacement() {
    run("undo_move_folder_keeps_replacement");
}

#[test]
fn trash_quota_failure() {
    run("trash_quota_failure");
}

#[test]
fn trash_timeout_after_local_failure() {
    run("trash_timeout_after_local_failure");
}

#[test]
fn rollback_copied_folder_without_access() {
    run("rollback_copied_folder_without_access");
}

#[test]
fn rollback_copied_folder_with_search_only() {
    run("rollback_copied_folder_with_search_only");
}

#[test]
fn undo_recovery_off_dispatch() {
    run("undo_recovery_off_dispatch");
}

#[test]
fn undo_recovery_collision() {
    run("undo_recovery_collision");
}

#[test]
fn undo_recovery_parent_replaced() {
    run("undo_recovery_parent_replaced");
}

#[test]
fn undo_recovery_parent_deleted() {
    run("undo_recovery_parent_deleted");
}

#[test]
fn undo_recovery_device_mismatch() {
    run("undo_recovery_device_mismatch");
}

#[test]
fn undo_recovery_partial_record() {
    run("undo_recovery_partial_record");
}

#[test]
fn publish_move_child_replaced() {
    run("publish_move_child_replaced");
}

#[test]
fn publish_copy_child_replaced() {
    run("publish_copy_child_replaced");
}

#[test]
fn folder_batch_low_limit() {
    run("folder_batch_low_limit");
}

#[test]
fn merge_undo_reuses_stage() {
    run("merge_undo_reuses_stage");
}

#[test]
fn undo_folder_keeps_edited_siblings() {
    run("undo_folder_keeps_edited_siblings");
}

#[test]
fn undo_folder_keeps_added_siblings() {
    run("undo_folder_keeps_added_siblings");
}

#[test]
fn undo_folder_keeps_chmodded_siblings() {
    run("undo_folder_keeps_chmodded_siblings");
}

#[test]
fn undo_folder_keeps_hidden_edit() {
    run("undo_folder_keeps_hidden_edit");
}

#[test]
fn move_folder_keeps_hidden_edit() {
    run("move_folder_keeps_hidden_edit");
}

#[test]
fn undo_shared_parent_race() {
    run("undo_shared_parent_race");
}

#[test]
fn undo_shared_parent_without_stage() {
    run("undo_shared_parent_without_stage");
}

#[test]
fn undo_unsaved_claim() {
    run("undo_unsaved_claim");
}

#[test]
fn fuse_move_keeps_replacement() {
    run("fuse_move_keeps_replacement");
}

#[test]
fn undo_recovery_unread_record() {
    run("undo_recovery_unread_record");
}

#[test]
fn undo_recovery_torn_record_keeps_item() {
    run("undo_recovery_torn_record_keeps_item");
}

#[test]
fn undo_recovery_stage_moved() {
    run("undo_recovery_stage_moved");
}

#[test]
fn undo_recovery_restores_all() {
    run("undo_recovery_restores_all");
}

#[test]
fn undo_recovery_silent_mount() {
    run("undo_recovery_silent_mount");
}

#[test]
fn undo_recovery_cancelled() {
    run("undo_recovery_cancelled");
}

#[test]
fn detached_history_releases_records() {
    run("detached_history_releases_records");
}

#[test]
fn full_record_store() {
    run("full_record_store");
}

#[test]
fn move_keeps_source_of_unread_copy() {
    run("move_keeps_source_of_unread_copy");
}

#[test]
fn record_without_attributes() {
    run("record_without_attributes");
}

#[test]
fn unsaved_record_keeps_folder() {
    run("unsaved_record_keeps_folder");
}

#[test]
fn unsaved_record_keeps_merge() {
    run("unsaved_record_keeps_merge");
}

#[test]
fn detached_batch_keeps_records() {
    run("detached_batch_keeps_records");
}

#[test]
fn recovery_stalled_rename() {
    run("recovery_stalled_rename");
}

#[test]
fn recovery_stalled_rename_cancelled() {
    run("recovery_stalled_rename_cancelled");
}

#[test]
fn full_store_move_keeps_late_replacement() {
    run("full_store_move_keeps_late_replacement");
}

#[test]
fn full_store_undo_keeps_late_replacement() {
    run("full_store_undo_keeps_late_replacement");
}

#[test]
fn full_store_move_keeps_hidden_replacement() {
    run("full_store_move_keeps_hidden_replacement");
}

#[test]
fn full_store_undo_keeps_hidden_replacement() {
    run("full_store_undo_keeps_hidden_replacement");
}

#[test]
fn full_store_move_keeps_nested_replacement() {
    run("full_store_move_keeps_nested_replacement");
}

#[test]
fn full_store_undo_keeps_nested_replacement() {
    run("full_store_undo_keeps_nested_replacement");
}

#[test]
fn full_store_move_accepts_late_publish() {
    run("full_store_move_accepts_late_publish");
}

#[test]
fn full_store_undo_accepts_late_publish() {
    run("full_store_undo_accepts_late_publish");
}
