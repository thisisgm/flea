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

// One test for each case that run.py knows by the same name.
macro_rules! cases {
    ($($case:ident)+) => {
        $(#[test]
        fn $case() {
            run(stringify!($case));
        })+
    };
}

cases! {
    copy_write_failure
    copy_killed_in_tree
    replace_killed_in_tree
    move_rename_failure
    move_cross_device_failure
    move_rollback_keeps_newer_destination
    move_killed_in_tree
    rename_collision_and_partial_batch
    trash_metadata_failure
    trash_killed_in_batch
    trash_delete_failure
    undo_newer_copy_and_rename
    undo_copy_keeps_concurrent_replacement
    undo_move_halfway_and_killed
    undo_trash_collision_and_denied
    undo_cross_device_enospc
    undo_unsupported_claim
    undo_invalid_claim
    undo_full_claim
    undo_public_claim_modes
    undo_shared_claim_batch
    move_batch_rollback_replacement
    move_batch_source_replacement
    move_batch_journal_replacement
    undo_folder_keeps_replacement
    undo_copy_retry_eio
    undo_copy_killed_after_claim
    undo_reuses_claim_batch
    undo_move_folder_keeps_replacement
    trash_quota_failure
    trash_timeout_after_local_failure
    rollback_copied_folder_without_access
    rollback_copied_folder_with_search_only
    undo_recovery_off_dispatch
    undo_recovery_collision
    undo_recovery_parent_replaced
    undo_recovery_parent_deleted
    undo_recovery_device_mismatch
    undo_recovery_partial_record
    publish_move_child_replaced
    publish_copy_child_replaced
    folder_batch_low_limit
    merge_undo_reuses_stage
    undo_folder_keeps_edited_siblings
    undo_folder_keeps_added_siblings
    undo_folder_keeps_chmodded_siblings
    undo_folder_keeps_hidden_edit
    move_folder_keeps_hidden_edit
    undo_shared_parent_race
    undo_shared_parent_without_stage
    undo_unsaved_claim
    fuse_move_keeps_replacement
    undo_recovery_unread_record
    undo_recovery_torn_record_keeps_item
    undo_recovery_stage_moved
    undo_recovery_restores_all
    undo_recovery_silent_mount
    undo_recovery_cancelled
    detached_history_releases_records
    full_record_store
    move_keeps_source_of_unread_copy
    record_without_attributes
    unsaved_record_keeps_folder
    unsaved_record_keeps_merge
    detached_batch_keeps_records
    recovery_stalled_rename
    recovery_stalled_rename_cancelled
    full_store_move_keeps_late_replacement
    full_store_undo_keeps_late_replacement
    full_store_move_keeps_hidden_replacement
    full_store_undo_keeps_hidden_replacement
    full_store_move_keeps_nested_replacement
    full_store_undo_keeps_nested_replacement
    full_store_move_accepts_late_publish
    full_store_undo_accepts_late_publish
    recovery_workers_stay_bounded
    undo_recovery_silent_records_folder
    undo_recovery_silent_record
    fuse_move_without_records_keeps_source
    full_store_move_keeps_source_of_missing_child
    fuse_move_without_records_undo_keeps_replacement
    fuse_copy_without_records_undo_keeps_replacement
    smb_move_without_records_undo_keeps_replacement
    smb_copy_without_records_undo_keeps_replacement
    recorded_folders_undo_on_fuse_and_smb
    evicted_record_undo_keeps_hidden_replacement
    evicted_record_undo_keeps_replacement_in_shared_memory
    evicted_record_undo_keeps_replacement_on_smb
    recorded_move_accepts_closed_folder
    unread_drive_move_keeps_source
    unread_drive_undo_keeps_replacement
    evicted_record_undo_keeps_replacement_of_unread_drive
    evicted_record_undo_keeps_replacement_of_unread_folder
    silent_look_keeps_first_reading
    undo_silent_drive_type
    undo_recovery_reads_past_open_file_limit
    undo_recovery_slow_records
    undo_recovery_slow_records_behind_taken_names
    undo_recovery_unopened_record
    redo_move_undo_keeps_replacement
    redo_move_undo_clears_own_copy
    redo_move_undo_keeps_same_tick_replacement
    redo_copy_undo_keeps_replacement
    redo_undo_clears_half_removed_copy
    copy_undo_keeps_replaced_link
    redo_copy_undo_keeps_replaced_link
    move_undo_keeps_replaced_folder
    redo_move_silent_drive_type
    redo_move_silent_drive_type_cancelled
    move_silent_drive_type
    full_store_move_silent_drive_type
    move_keeps_source_of_replaced_link
    link_target_not_shown
    link_refused_on_other_drive
    link_target_rewritten
    link_with_padded_target_is_another
    redo_move_swapped_for_silent_drive
    merge_undo_unread_drive_keeps_everything
    merge_undo_missing_drive_keeps_everything
    absolute_link_shown_as_the_relative_one
    sweep_keeps_replaced_link
    copy_undone_after_move_between_drives
    undo_list_goes_on_after_unsaved_claim
}
