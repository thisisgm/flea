// Recorded, identity-checked recovery of interrupted claims; only inactive journals may be replayed.
use flea::bytename::ExactText as _;
use super::lend::{take_back_all, Folder, Holder, Locked};
use super::{fd_path, identity, open_dir, rename, Identity, Node};
use crate::backend::trashmanifest::{Manifest, Op, Outcome, Records, Refusal, Refuse};
use crate::json::{escape, field_str, field_usize};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
#[path = "syncs.rs"]
mod syncs;
pub use syncs::FolderSyncs;

#[path = "records.rs"]
mod records;
#[cfg(test)]
pub(in crate::backend::trashdelete) use records::TEST_RECORD_WRITE_ERR;
pub(super) use records::RecordInput;
#[path = "batch.rs"]
pub(super) mod batch;
#[path = "mount_view.rs"]
pub(super) mod mount_view;
use mount_view::MountView;

pub(super) const FINISHED: &[u8] = b"flea recovery complete 1";
const PART: &str = ".review.part";

#[cfg(test)]
thread_local! {
    pub(in crate::backend::trashdelete) static ITEM_BARRIERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn recovery_root() -> Result<PathBuf, String> {
    let state = match crate::userfile::env_dir("XDG_STATE_HOME") {
        Some(path) => path,
        None => crate::userfile::home()?.join(".local/state"),
    };
    Ok(state.join("flea/recovery"))
}

// A record that cannot be kept stops the step before anything is claimed; the caller names the step.
fn unkept(detail: &str) -> Refusal {
    Refusal::new(Outcome::NoRecord(Op::Delete), detail).because("the recovery record could not be written")
}
fn written<T>(result: Result<T, String>, what: &str) -> Result<T, Refusal> {
    result.map_err(|e| unkept(&format!("{what}: {e}")))
}
// Replay holds a record of what a claim moved: a record whose own file will not clear is a leftover, not a loss.
fn left(detail: &str, reason: &str) -> Refusal {
    Refusal::new(Outcome::RecordLeft(None), detail).because(reason)
}

fn unchanged_quarantine(path: &Path, quarantine: &File) -> Result<(), Refusal> {
    if !same_node(
        &identity(path).refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?,
        &Identity::of(
            &quarantine
                .metadata()
                .refuse(Outcome::RecordLeft(None), "Quarantine unreadable")?,
        ),
    ) {
        return Err(left(
            "Recovery quarantine changed before cleanup; it was preserved.",
            "the temporary folder changed",
        ));
    }
    Ok(())
}

pub(super) struct Recovery {
    path: PathBuf,
    record: Manifest,
    batch: Option<batch::Ticket>,
    cleanup: Option<batch::Cleanup>,
    metadata: Option<Identity>,
    metadata_pending: bool,
    same_dir_versioned: bool,
    same_dir_claim_open: bool,
}
impl Recovery {
    // Where the quarantine opened, its items stay recoverable at that path; before that, nothing was moved.
    fn replay(&mut self) -> Result<(), Refusal> {
        let mut opened = None;
        self.replay_into(&mut opened).map_err(|error| {
            if matches!(error.outcome(), Outcome::RecordLeft(_) | Outcome::Text(_)) { return error; }
            error.wrap(match opened { Some(at) => Outcome::Held(at), None => Outcome::NothingMoved })
        })
    }
    fn replay_into(&mut self, opened: &mut Option<PathBuf>) -> Result<(), Refusal> {
        let records = self.record.records();
        let mut tree_start = 0;
        let header = records
            .next(&mut tree_start)
            .changed("Recovery record unreadable")?
            .changed("Recovery record has no header.")?;
        let header = String::from_utf8(header)
            .ok()
            .changed("Recovery header is not valid text.")?;
        let version = field_usize(&header, "version");
        if !matches!(version, Some(1 | 2)) {
            return Err(Refusal::changed("Unsupported recovery record version."));
        }
        let path = |key: &str| -> Result<PathBuf, Refusal> {
            let value = flea::bytename::exact(
                field_str(&header, key).changed(&format!("Recovery record has no {}.", key))?,
            );
            if !value.is_absolute()
                || value.file_name().is_none()
                || value
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                return Err(Refusal::changed(format!(
                    "Recovery record has an invalid {} path.",
                    key
                )));
            }
            Ok(value)
        };
        let expected = |key: &str| Identity::from_saved(&field_str(&header, key).changed(&format!("Recovery record has no {} identity.", key))?);
        let source = path("source")?;
        let quarantine_path = path("quarantine")?;
        let quarantine_name = quarantine_path.file_name().changed("Missing quarantine name.")?.to_string_lossy();
        let expected_name = format!("{}.review", quarantine_name);
        if !quarantine_name.starts_with(".flea-delete-") || self.path.file_name().and_then(OsStr::to_str) != Some(expected_name.as_str())
            || quarantine_path.parent() != source.parent() {
            return Err(Refusal::changed("Recovery record does not name its own quarantine."));
        }
        let parent = open_dir(source.parent().changed("Missing recovery source parent.")?)?;
        let (saved_parent, live_parent) = (expected("parent")?, Identity::of(&parent.metadata().changed("Recovery source folder unreadable")?));
        let view = MountView::of(&source, &saved_parent, &live_parent);
        if !same_node(&view.home(&saved_parent, live_parent), &saved_parent) {
            return Err(Refusal::changed("Recovery source folder changed; no item was moved."));
        }
        let quarantine = match open_dir(&quarantine_path) {
            Ok(directory) => directory,
            Err(error) => {
                if matches!(quarantine_path.symlink_metadata(), Err(error) if error.kind() == std::io::ErrorKind::NotFound) {
                    if super::gvfs_claim::last_record(&records, tree_start)?.as_deref() == Some(FINISHED) { return Ok(()); }
                    return Err(Refusal::changed("Recovery quarantine is missing without a completion record; the journal was preserved."));
                }
                return Err(error);
            }
        };
        *opened = Some(quarantine_path.clone());
        let saved_quarantine = expected("quarantineIdentity")?;
        if !same_node(&view.home(&saved_quarantine, Identity::of(&quarantine.metadata().changed("Recovery quarantine unreadable")?)), &saved_quarantine) {
            return Err(Refusal::changed(format!("Recovery quarantine changed; data preserved at {}.", quarantine_path.display())));
        }
        let payload = expected("payload")?;
        let name = source.file_name().changed("Missing recovery source name.")?;
        let destination = field_str(&header, "destination").unwrap_or_default();
        if version == Some(2) && (!destination.is_empty() || !super::gvfs_claim::is_gvfs(&source)) {
            return Err(Refusal::changed("Unsupported recovery record version."));
        }
        // A restore lends nothing, so a marker beside its record is no lend of Flea's and is refused below.
        if destination.is_empty() {
            take_back_all(&records, tree_start, &quarantine, (&parent, name), &view)?;
        }
        let claimed_payload = fd_path(&quarantine, OsStr::new("payload"));
        if let Some(current) = optional_identity(&claimed_payload)? {
            if !payload.matches_survivor(&view.moved(&payload, current)) { return Err(Refusal::changed("Recovery payload identity changed.")); }
        } else if let Some(current) = optional_identity(&fd_path(&parent, name))?.map(|live| view.home(&payload, live))
            && same_node(&current, &payload) && !payload.matches_survivor(&current) {
                return Err(Refusal::changed("Returned recovery payload changed; metadata was preserved."));
            }
        let metadata_path = fd_path(&quarantine, OsStr::new("metadata"));
        if let Some(current) = optional_identity(&metadata_path)?
            && view.moved(&expected("metadata")?, current.clone()) != expected("metadata")? { return Err(Refusal::changed("Recovery Trash metadata changed.")); }
        let interrupted_node = |name: &OsStr| -> Result<Option<(u64, Node)>, Refusal> {
            if name == "payload" || name == "metadata" { return Ok(None); }
            // Sample claim name: "entry-72", the byte offset of its framed node in the saved tree.
            let at = name.to_str().and_then(|name| name.strip_prefix("entry-")).and_then(|value| value.parse::<u64>().ok())
                .filter(|at| name == OsStr::new(&format!("entry-{}", at)))
                .changed("Unrecognized recovery data; no item was moved.")?;
            let mut offset = tree_start.checked_add(at).changed("Invalid recovery child offset.")?;
            let record = records.next(&mut offset).changed("Recovery record unreadable")?.changed("Recovery child has no review record.")?;
            Ok(Some((at, Node::decode(&record)?)))
        };
        // Validate all claims before returning children or cleaning completed metadata.
        for entry in std::fs::read_dir(fd_path(&quarantine, OsStr::new("."))).changed("Recovery quarantine unreadable")? {
            let claimed_name = entry.changed("Recovery quarantine unreadable")?.file_name();
            if let Some((_, node)) = interrupted_node(&claimed_name)?
                && !node.identity.matches_survivor(&view.moved(&node.identity, identity(&fd_path(&quarantine, &claimed_name)).changed("Claimed recovery child unreadable")?)) {
                    return Err(Refusal::changed("Claimed recovery child changed; no item was moved."));
                }
        }
        for entry in std::fs::read_dir(fd_path(&quarantine, OsStr::new("."))).changed("Recovery quarantine unreadable")? {
            let entry = entry.changed("Recovery quarantine unreadable")?;
            let claimed_name = entry.file_name();
            let Some((at, node)) = interrupted_node(&claimed_name)? else { continue; };
            let claimed = identity(&fd_path(&quarantine, &claimed_name)).changed("Claimed recovery child unreadable")?;
            if !node.identity.matches_survivor(&view.moved(&node.identity, claimed.clone())) {
                return Err(Refusal::changed("Claimed recovery child changed; no item was moved."));
            }
            let (child_parent, child_name, reviewed) = if node.relative.as_os_str().is_empty() || identity(&fd_path(&quarantine, OsStr::new("payload"))).is_ok() {
                reviewed_parent(&records, tree_start, &quarantine, OsStr::new("payload"), &node.relative, &payload, (&view, true))?
            } else {
                if !payload.matches_survivor(&view.home(&payload, identity(&fd_path(&parent, name)).changed("Recovery payload unreadable")?)) { return Err(Refusal::changed("Recovery payload is unavailable.")); }
                reviewed_parent(&records, tree_start, &parent, name, &node.relative, &payload, (&view, false))?
            };
            #[cfg(test)]
            super::directory_tests::parent_reviewed();
            let folder = match reviewed {
                Some((identity, at)) => Folder::reviewed(child_parent.try_clone().changed("Could not hold a recovery folder")?, &identity, at, &quarantine),
                None => None,
            };
            Locked::item(&quarantine, &claimed_name, &claimed, at, &quarantine).within(folder.map(Holder::Reviewed))
                .rename(&quarantine, &claimed_name, &child_parent, &child_name)
                .map_err(|e| Refusal::changed(format!("Could not return interrupted child without overwriting: {}", e)))?;
        }
        let had_payload = match claimed_payload.symlink_metadata() {
            Ok(metadata) => {
                let claimed = Identity::of(&metadata);
                if !payload.matches_survivor(&view.moved(&payload, claimed.clone())) { return Err(Refusal::changed("Recovery payload identity changed.")); }
                Locked::item(&quarantine, OsStr::new("payload"), &claimed, 0, &quarantine)
                    .rename(&quarantine, OsStr::new("payload"), &parent, name)
                    .map_err(|e| Refusal::changed(format!("Could not return interrupted item without overwriting: {}", e)))?;
                true
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(Refusal::changed(error.to_string())),
        };
        let metadata = match metadata_path.symlink_metadata() {
            Ok(metadata) => Some(metadata),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(Refusal::changed(format!(
                    "Could not inspect interrupted Trash metadata: {}",
                    error
                )))
            }
        };
        if let Some(metadata) = metadata {
            if view.moved(&expected("metadata")?, Identity::of(&metadata)) != expected("metadata")? {
                return Err(Refusal::changed("Recovery Trash metadata changed."));
            }
            if had_payload
                || identity(&fd_path(&parent, name))
                    .map(|current| payload.matches_survivor(&view.home(&payload, current)))
                    .unwrap_or(false)
            {
                let info = path("info")?;
                let infos = open_dir(info.parent().changed("Missing Trash metadata parent.")?)?;
                let saved_infos = expected("infoParent")?;
                let live_infos = Identity::of(
                    &infos
                        .metadata()
                        .changed("Trash metadata folder unreadable")?,
                );
                if !same_node(&view.home(&saved_infos, live_infos), &saved_infos) {
                    return Err(Refusal::changed(
                        "Recovery Trash metadata folder changed; metadata was preserved.",
                    ));
                }
                rename(
                    &quarantine,
                    OsStr::new("metadata"),
                    &infos,
                    info.file_name().changed("Missing Trash metadata name.")?,
                )
                .map_err(|e| {
                    Refusal::changed(format!(
                        "Could not return interrupted Trash metadata without overwriting: {}",
                        e
                    ))
                })?;
            } else {
                if !destination.is_empty()
                    && !identity(&flea::bytename::view(&destination))
                        .map(|current| view.is_moved(&payload, current))
                        .unwrap_or(false)
                {
                    return Err(Refusal::changed(
                        "Interrupted restore has no verified destination; metadata was preserved.",
                    ));
                }
                std::fs::remove_file(&metadata_path)
                    .changed("Could not clean completed Trash metadata")?;
            }
        }
        if destination.is_empty() && super::gvfs_claim::is_gvfs(&source) {
            super::gvfs_claim::recover_same_dir(
                &super::gvfs_claim::SameDirRecovery {
                    records: &records,
                    tree_start,
                    source: &source,
                    parent: &parent,
                    name,
                    quarantine: &quarantine,
                    quarantine_name: &quarantine_name,
                    payload: &payload,
                },
                opened,
            )?;
        }
        self.remove_empty(&quarantine_path, &quarantine, &parent)?;
        Ok(())
    }
}
pub(super) fn same_node(left: &Identity, right: &Identity) -> bool {
    left.dev == right.dev && left.ino == right.ino && left.mode & 0o170000 == right.mode & 0o170000
}
pub(super) fn optional_identity(path: &Path) -> Result<Option<Identity>, Refusal> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(Some(Identity::of(&metadata))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Refusal::changed(format!("Could not inspect recovery item {}: {}", path.display(), error))),
    }
}

// The folder a claimed child goes back to, its name there, and that folder's identity as it passed the review check on this handle, with its record's offset; the item itself has none.
type ReviewedParent = (File, OsString, Option<(Identity, u64)>);
pub(super) fn reviewed_parent(records: &Records, tree_start: u64, base: &File, root: &OsStr,
    relative: &Path, payload: &Identity, (view, moved): (&MountView, bool)) -> Result<ReviewedParent, Refusal> {
    if relative.as_os_str().is_empty() {
        return Ok((base.try_clone().changed("Could not duplicate a recovery handle")?, root.to_os_string(), None));
    }
    let mut directory = open_dir(&fd_path(base, root))?;
    let mut held = (Identity::of(&directory.metadata().changed("Recovery payload unreadable")?), 0);
    if !payload.matches_survivor(&view.read(moved, payload, held.0.clone())) {
        return Err(Refusal::changed("Recovery payload changed before returning its child."));
    }
    let mut cursor = tree_start;
    let mut prefix = PathBuf::new();
    for component in relative.parent().changed("Missing recovery child parent.")?.components() {
        let std::path::Component::Normal(name) = component else { return Err(Refusal::changed("Invalid recovery child parent.")); };
        prefix.push(name);
        // Saved nodes are breadth-first, so each deeper ancestor follows the previous one in the stream.
        let (reviewed, at) = loop {
            let at = cursor - tree_start;
            let record = records.next(&mut cursor).changed("Recovery record unreadable")?.changed("Recovery ancestor has no review record.")?;
            let node = Node::decode(&record)?;
            if node.relative == prefix { break (node.identity, at); }
        };
        let next = open_dir(&fd_path(&directory, name))?;
        held = (Identity::of(&next.metadata().changed("Recovery child folder unreadable")?), at);
        if !reviewed.matches_survivor(&view.read(moved, &reviewed, held.0.clone())) {
            return Err(Refusal::changed("Recovery child folder changed; no child was moved."));
        }
        directory = next;
    }
    Ok((directory, relative.file_name().changed("Missing recovery child name.")?.to_os_string(), Some(held)))
}

#[derive(Default)]
pub struct RecoveryReport {
    pub recovered: usize,
    pub failures: Vec<String>,
}
pub fn recover(root: &Path) -> Result<RecoveryReport, Refusal> {
    if !root.is_absolute() { return Err(Refusal::new(Outcome::NothingMoved, "Recovery storage requires an absolute folder.").logged()); }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(RecoveryReport::default()),
        Err(error) => return Err(Refusal::os(Outcome::NothingMoved, &format!("Could not read recovery folder {}", root.display()), &error).logged()),
    };
    recover_entries(root, entries)
}
fn recover_entries(root: &Path, entries: impl IntoIterator<Item = std::io::Result<std::fs::DirEntry>>) -> Result<RecoveryReport, Refusal> {
    let mut result = RecoveryReport::default();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                result.failures.push(format!("{}: {}", root.display(),
                    Refusal::os(Outcome::RecoveryUnreadable(root.to_path_buf()), "Could not read the recovery folder", &error).logged()));
                break;
            }
        };
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| name.starts_with(".flea-delete-") && name.ends_with(PART)) {
            // The lock tells a live writer from a killed one; a part that is already renamed or gone needs nothing.
            if let Ok(Some(_locked)) = Manifest::open_inactive(&entry.path()) { let _ = std::fs::remove_file(entry.path()); }
            continue;
        }
        if !name.to_str().map(|name| name.starts_with(".flea-delete-") && name.ends_with(".review")).unwrap_or(false) { continue; }
        let path = entry.path();
        let result_for_record = (|| {
            let Some(record) = Manifest::open_inactive(&path).refuse(Outcome::NothingMoved, "Could not open the recovery record")? else { return Ok(false); };
            let mut recovery = Recovery { path: path.clone(), record, batch: None, cleanup: None, metadata: None, metadata_pending: false, same_dir_versioned: false, same_dir_claim_open: false };
            recovery.replay()?;
            recovery.complete()?;
            Ok::<bool, Refusal>(true)
        })();
        match result_for_record {
            Ok(true) => result.recovered += 1,
            Ok(false) => {}
            Err(error) => result.failures.push(format!("{}: {}", path.display(), error.logged())),
        }
    }
    Ok(result)
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
