use super::sshfs::{
    is_in_flight, is_transport_error, run_bounded_cancellable, transport_message, STALL_DEADLINE,
};
use super::sshfs_restore::{
    restore_in, RestoreError, RestoreSignals, TargetTrash, RESTORE_TIMED_OUT, VERIFY_FAILED,
};
use super::{destdir, locations, mount_body, mountinfo, records};
use crate::backend::trash::Entry;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

pub(super) fn restore_sshfs(entry: &Entry) -> Option<Result<(), String>> {
    let raw = entry.uri.strip_prefix(records::PREFIX)?;
    let path = PathBuf::from(OsString::from_vec(crate::paths::percent_decode_bytes(raw)));
    if path
        .components()
        .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return None;
    }
    let mounts = mountinfo::topdir_mounts_in(&mount_body());
    let (mount, _, kind) = mountinfo::deepest_topdir(&path, &mounts)?;
    if *kind != mountinfo::TopdirKind::Remote {
        return None;
    }
    let Some(name) = path.file_name().map(OsStr::to_os_string) else {
        return Some(Err(VERIFY_FAILED.into()));
    };
    let target = destdir::spelled(&entry.original).into_owned();
    if !lexical_inside_mount(mount, &target) {
        return Some(Err(VERIFY_FAILED.into()));
    }
    if is_in_flight(&target) {
        return Some(Err(
            "an item at that path is still moving to the Trash".into()
        ));
    }
    let held = match super::remote_replace::pin_held(&entry.original) {
        Ok(held) => held,
        Err(_) => return Some(Err(VERIFY_FAILED.into())),
    };
    Some(restore_sshfs_bounded(
        mount.clone(),
        path,
        name,
        target,
        held,
        STALL_DEADLINE,
    ))
}

pub(super) fn lexical_inside_mount(mount: &Path, target: &Path) -> bool {
    if !target.is_absolute()
        || !target.starts_with(mount)
        || target == mount
        || target
            .components()
            .any(|p| matches!(p, Component::ParentDir | Component::CurDir))
    {
        return false;
    }
    let uid = crate::backend::manifestdir::current_uid();
    !target.starts_with(mount.join(".Trash"))
        && !target.starts_with(mount.join(format!(".Trash-{uid}")))
}

fn restore_sshfs_bounded(
    mount: PathBuf,
    uri_path: PathBuf,
    name: OsString,
    target: PathBuf,
    held: Option<(File, usize)>,
    silence: Duration,
) -> Result<(), String> {
    let rename_started = Arc::new(AtomicBool::new(false));
    let started_worker = Arc::clone(&rename_started);
    let outcome = run_bounded_cancellable(silence, move |answered, cancelled| {
        let pending = match locations::open_uri_handles(&mount, &uri_path, answered) {
            Ok(Some(loc)) => loc,
            Ok(None) => return Err(VERIFY_FAILED.into()),
            Err(e) if is_transport_error(&e) => return Err(transport_message(&e, false).into()),
            Err(_) => return Err(VERIFY_FAILED.into()),
        };
        let signals = RestoreSignals {
            answered,
            cancelled,
            rename_started: &started_worker,
        };
        restore_in(
            match &held {
                Some((folder, below)) => TargetTrash::Held(&pending, folder, *below),
                None => TargetTrash::Pending(&pending),
            },
            &name,
            &target,
            &signals,
            || {},
        )
    });
    match outcome {
        Some(result) => result.map_err(RestoreError::alone),
        None if rename_started.load(Ordering::Acquire) => {
            Err(RestoreError::unknown(RESTORE_TIMED_OUT).alone())
        }
        None => Err(RESTORE_TIMED_OUT.into()),
    }
}
