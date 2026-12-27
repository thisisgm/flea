// Menu snapshots own selected identities; registry work runs only after an explicit menu action.
use crate::backend::opsreq::destdir::DestDir;
use crate::backend::opsreq::OpMsg;
use flea::bytename::ExactText as _;
use super::menu_registry::{self, Registry};
pub(crate) use super::menu_slot::Listed;
use super::menu_slot::{CloseOnExit, MenuSlot, Sent};
use super::trashmanifest::Cancellation;
use crate::json::{escape, field_bool, field_str, field_usize};
use std::fs::{Metadata, OpenOptions};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicUsize, Ordering};

// The sentence every backend refusal of a menu selection that no longer matches uses, the one the UI shows for a stale route; selected_path alone names one missing item.
pub(crate) const SELECTION_CHANGED: &str = "Selected items changed; reopen the menu.";
const MENU_STOPPED: &str = "The menu stopped answering; reopen this window.";
const DELETE_EXPIRED: &str = "The delete confirmation expired; confirm again.";

#[path = "menu_remote.rs"]
pub(super) mod remote;
#[path = "menu_selection.rs"]
mod selection;
mod snapshot;
pub(crate) use selection::{validate_sources, validate_with};
#[path = "menu_worker.rs"]
mod worker;
#[path = "menu_deleting.rs"]
mod deleting;
#[path = "menu_response.rs"]
mod wire;
pub(super) use wire::application_entries;
pub(crate) use wire::response;

pub struct MenuActions {
    slot: Arc<MenuSlot>,
    catalogue: Arc<MenuSlot>,
    replies: Sender<OpMsg>,
    snapshot: Arc<Mutex<Snapshot>>,
    cancellation: Mutex<Cancellation>,
    // The claimed delete's own menu id and cancellation, which another menu never moves.
    deleting: Mutex<(usize, Cancellation)>,
    cancel_wake: remote::CancelWake,
    registry: Registry,
    catalogue_registry: Registry,
    requested_id: AtomicUsize,
    restoration: Arc<Mutex<(usize, Vec<Selected>)>>,
}
impl MenuActions {
    pub(crate) fn retain_survivors(&self, id: usize, matches: &mut Vec<(&str, usize)>) -> Result<(), String> {
        let restoration = self.restoration.lock().map_err(|_| MENU_STOPPED)?;
        if id == 0 || restoration.0 != id { return Err("The items changed; select them again.".into()); }
        let originals: HashMap<_, _> = restoration.1.iter().map(|item| (item.path.as_path(), item)).collect();
        matches.retain(|(path, _)| originals.get(&*flea::bytename::view(path)).is_some_and(|item| item.current().is_ok()));
        Ok(())
    }
    pub(crate) fn provider_destination(&self, id: usize, dest: &Path) -> Result<Option<Selected>, String> {
        let snapshot = self.snapshot.lock().map_err(|_| MENU_STOPPED)?;
        if snapshot.id != id { return Err(SELECTION_CHANGED.into()); }
        if snapshot.provider_transfer {
            snapshot.check_provider_destination(dest)?;
            return Ok(snapshot.provider_destination.clone());
        }
        Ok(None)
    }
    #[cfg(test)]
    pub fn request(&self, line: String, paths: Vec<String>, cursor: Option<String>) -> bool {
        self.request_listed(line, paths, cursor, Listed::default())
    }
    pub(crate) fn request_listed(&self, line: String, paths: Vec<String>, cursor: Option<String>, listed: Listed) -> bool {
        let op = field_str(&line, "op").unwrap_or_default();
        if op == "delete" { return self.start_delete(line); }
        let mut cancellation = self.cancellation.lock().unwrap();
        if op == "snapshot" || op == "close" {
            let id = field_usize(&line, "id").unwrap_or(0);
            if op == "close" { self.cancel_delete(id); }
            if op == "close" && self.requested_id.load(Ordering::Relaxed) != id {
                let _ = self.replies.send(OpMsg::Meta { line: response(&line, Ok(String::new())) });
                return false;
            }
            *cancellation = cancellation.next();
            self.cancel_wake.notify();
            self.requested_id.store(if op == "snapshot" { id } else { 0 }, Ordering::Relaxed);
            *self.snapshot.lock().unwrap() = Snapshot::default();
            if let Some(error) = [self.registry.cancel(), self.catalogue_registry.cancel()].into_iter().find_map(Result::err) {
                let _ = self.replies.send(OpMsg::Meta { line: response(&line, Err(error)) });
                return false;
            }
            if op == "close" {
                let _ = self.replies.send(OpMsg::Meta { line: response(&line, Ok(String::new())) });
                return false;
            }
        }
        let mounts = remote::capture_mounts();
        let refusal = match (if op == "applications" { &self.catalogue } else { &self.slot }).send((line, paths, cursor, listed, cancellation.clone(), mounts)) {
            Sent::Queued => return true,
            Sent::Displaced(older, waited) => {
                for job in std::iter::once(older).chain(waited) {
                    let _ = self.replies.send(OpMsg::Meta { line: worker::cancelled_reply(&job.0) });
                }
                return true;
            }
            Sent::Busy(refused) => (refused.0, "A menu request is still running; try again when it finishes."),
            Sent::Closed(refused) => (refused.0, MENU_STOPPED),
        };
        let reply = response(&refusal.0, Err(refusal.1.into()));
        let _ = self.replies.send(OpMsg::Meta { line: reply });
        false
    }
}

impl Drop for MenuActions {
    fn drop(&mut self) {
        self.cancellation.lock().unwrap().next();
        self.deleting.lock().unwrap().1.next();
        self.cancel_wake.notify();
        self.slot.close();
        self.catalogue.close();
        for registry in [&self.registry, &self.catalogue_registry] {
            if let Err(error) = registry.cancel() { eprintln!("flea: {}", error); }
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    pub(super) id: usize,
    pub(super) items: Vec<Selected>,
    pub(super) cursor: Option<Selected>,
    pub(super) deletion: Option<Arc<super::menudelete::Review>>,
    pub(super) provider_destination: Option<Selected>,
    provider_transfer: bool,
    validated_send: Option<(super::jobwork::SendTransport, Vec<Selected>)>,
}

// The lock must already be held when cancellation is checked, or close can be followed by a stale publication.
fn publish_snapshot(mut published: MutexGuard<'_, Snapshot>, state: Snapshot, cancel: &Cancellation) {
    if cancel.check().is_ok() { *published = state; }
}
#[derive(Clone, Debug)]
pub(crate) struct Selected {
    pub path: PathBuf,
    dev: u64,
    ino: u64,
    kind: u32,
    mode: u32,
    // True when seeded from GVFS Listing.gio_meta; mutating checks still lstat and match device and kind.
    listed: bool,
    retry: Option<super::undo::ItemIdentity>,
    /// What an item says when this is its destination and no longer stands.
    pub gone: &'static str,
}
const PROVIDER_GONE: &str = "Dropbox account folder changed or disappeared; this item was not moved.";
impl Selected {
    /// The directory a listing read for a folder open in place; a link or another folder at its name is not it.
    pub(crate) fn opened(path: &str, (dev, ino): (u64, u64)) -> Self {
        let kind = 0o040000;
        let gone = super::opsreq::destdir::DEST_REPLACED;
        Self { path: flea::bytename::exact(path), dev, ino, kind, mode: kind, listed: false, retry: None, gone }
    }
    pub(super) fn from_gio(path: &str, meta: super::listing::GioMeta, dev: u64) -> Result<Self, String> {
        let path = flea::bytename::exact(path);
        if !path.is_absolute() || path.file_name().is_none() {
            return Err("Menu selection requires an absolute item path.".into());
        }
        Ok(Self { path, dev, ino: 0, kind: meta.mode & 0o170000, mode: meta.mode, listed: true, retry: None, gone: PROVIDER_GONE })
    }
    pub(super) fn listed_info(&self) -> Option<(bool, bool)> { self.listed.then_some((self.kind == 0o040000, self.kind == 0o100000)) }
    pub(crate) fn inspect(path: &str) -> Result<Self, String> {
        let path = flea::bytename::exact(path);
        if !path.is_absolute() || path.file_name().is_none() {
            return Err("Menu selection requires an absolute item path.".into());
        }
        #[cfg(test)]
        remote::test_seams::hold_path(&path);
        let meta = path.symlink_metadata().map_err(|e| {
            format!(
                "Could not inspect selected item {}: {}.",
                path.display(),
                crate::error::io_message(&e)
            )
        })?;
        Ok(Self {
            path,
            dev: meta.dev(),
            ino: meta.ino(),
            kind: meta.mode() & 0o170000,
            mode: meta.mode(),
            listed: false,
            retry: None,
            gone: PROVIDER_GONE,
        })
    }
    pub(crate) fn retry_item(path: PathBuf, identity: super::undo::ItemIdentity) -> Self {
        let (dev, ino, kind) = identity.parts();
        Self {
            path,
            dev,
            ino,
            kind,
            mode: kind,
            listed: false,
            retry: Some(identity),
            gone: PROVIDER_GONE,
        }
    }
    pub(crate) fn retry_identity(&self) -> Option<super::undo::ItemIdentity> {
        self.retry.clone()
    }
    pub(super) fn is_dir(&self) -> bool { self.kind == 0o040000 }
    pub(crate) fn is_symlink(&self) -> bool { self.kind == 0o120000 }
    /// Whether opened metadata is this very item, whatever name reached it.
    pub(crate) fn is(&self, meta: &Metadata) -> bool {
        if self.listed {
            return self.dev != 0 && (meta.dev(), meta.mode() & 0o170000) == (self.dev, self.kind);
        }
        (meta.dev(), meta.ino(), meta.mode() & 0o170000) == (self.dev, self.ino, self.kind)
    }
    pub(crate) fn current(&self) -> Result<Metadata, String> {
        #[cfg(test)]
        remote::test_seams::hold_path(&self.path);
        let meta = self
            .path
            .symlink_metadata()
            .map_err(|_| "Selected item moved or disappeared; reopen the menu.")?;
        if !self.is(&meta)
            || self.retry.as_ref().is_some_and(|expected| {
                !expected.same_item(&super::undo::ItemIdentity::record(&meta))
            })
        {
            return Err("Selected item changed; reopen the menu.".into());
        }
        Ok(meta)
    }
}

impl Snapshot {
    fn perform(&mut self, id: usize, op: &str, line: &str, registry: &Registry, cancel: &Cancellation) -> Result<String, String> {
        if id == 0 || id != self.id || self.items.is_empty() {
            return Err(SELECTION_CHANGED.into());
        }
        if let Some((action, transport)) = selection::send_validation(op, line) {
            return self.validate_send(&action, transport, cancel);
        }
        if op == "checkDelete" {
            let token = field_usize(line, "token").unwrap_or(0);
            let review = self.deletion.as_ref().filter(|review| token > 0 && review.token == token)
                .ok_or(DELETE_EXPIRED)?;
            return Ok(format!(r#""valid":{}"#, review.validate(cancel).is_ok()));
        }
        if op == "refreshDelete" {
            self.deletion = None;
            let mut current = Vec::new();
            for item in &self.items {
                cancel.check()?;
                match item.path.symlink_metadata() {
                    Ok(_) => { cancel.note_progress(); current.push(Selected::inspect(&item.path.exact_text())?); cancel.note_progress(); }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => cancel.note_progress(),
                    Err(error) => return Err(format!("Could not inspect {}: {}.", item.path.display(), error)),
                }
            }
            self.items = current;
        }
        if op == "prepareDelete" { self.deletion = None; }
        if op != "applications" { for item in &self.items { cancel.check()?; item.current()?; cancel.note_progress(); } }
        if op == "providerDestination" {
            let dest = field_str(line, "dest").unwrap_or_default();
            let selected = Selected::inspect(&dest)?; cancel.note_progress();
            if !selected.current()?.is_dir() { return Err("The Dropbox account path is not a folder.".into()); }
            cancel.note_progress();
            self.provider_destination = Some(selected);
            return Ok(String::new());
        }
        if op == "prepareDelete" || op == "refreshDelete" {
            let review = super::menudelete::Review::prepare(&self.items, &std::env::temp_dir(), cancel)?;
            let reply = format!(r#""token":{},"count":{},"bytes":{}"#, review.token, review.count, review.bytes);
            self.deletion = Some(Arc::new(review));
            return Ok(reply);
        }
        if op == "validate" || op == "activate" {
            let action = field_str(line, "action").unwrap_or_default();
            if action == "dropbox" || action == "sharelink" {
                self.check_provider_destination(&flea::bytename::view(&field_str(line, "dest").unwrap_or_default()))?;
            }
            if op == "activate" { self.provider_transfer = action == "dropbox"; }
            // Issue 397: a selection of several archives names each one, and each runs its own extract.
            if action == "extract" && self.items.len() > 1 {
                let mut paths = Vec::with_capacity(self.items.len());
                for item in &self.items {
                    cancel.check()?; item.current()?; cancel.note_progress();
                    paths.push(format!(r#""{}""#, escape(&item.path.exact_text())));
                }
                return Ok(format!(
                    r#""action":"{}","paths":[{}]"#,
                    escape(&action),
                    paths.join(",")
                ));
            }
            if action == "extract" {
                let cursor = self.extract_item()?;
                cursor.current()?;
                return Ok(format!(r#""action":"{}","paths":["{}"]"#, escape(&action), escape(&cursor.path.exact_text())));
            }
            if action.starts_with("taildrop:") || action == "sharelink" {
                let cursor = self.cursor.as_ref().ok_or("The item under the cursor changed; reopen the menu.")?;
                cursor.current()?;
                return Ok(format!(r#""action":"{}","paths":["{}"]"#, escape(&action), escape(&cursor.path.exact_text())));
            }
            let needs_paths = op == "validate" || matches!(action.as_str(), "copy" | "cut" | "compare" | "copypath" | "copyAs" | "copyPath" | "copyRelative" | "copyName" | "copyStem" | "copydirpath" | "copyUri" | "copyQuoted" | "showOriginal" | "makeExecutable" | "pasteAs" | "pasteLink" | "pasteAbsoluteLink" | "pasteHardLink" | "addFavourite" | "localsend") || action.starts_with("compress:") || action.starts_with("runScript:") || action.starts_with("localsend:") || action.starts_with("copyAs:") || action.starts_with("pasteAs:");
            let paths: Vec<String> = if needs_paths { self.items.iter().map(|i| format!(r#""{}""#, escape(&i.path.exact_text()))).collect() } else { Vec::new() };
            return Ok(format!(r#""action":"{}","paths":[{}],"dest":"{}""#,
                escape(&action), paths.join(","),
                escape(&field_str(line, "dest").unwrap_or_default())));
        }
        if self.items.len() > 1 && matches!(op, "applications" | "openWith") { return super::menu_many::perform(op, &self.items, line, registry, cancel); }
        if self.items.len() != 1 { return Err("This action requires one selected item.".into()); }
        let item = &self.items[0];
        if op == "applications" { return super::menu_many::single_applications(item, field_bool(line, "installed"), registry, cancel); }
        let meta = item.current()?; cancel.note_progress();
        match op {
            "properties" => super::menuproperties::single(item, &meta, cancel),
            "openWith" => {
                let app = menu_registry::resolve(&field_str(line, "application").unwrap_or_default(), cancel)?;
                item.current()?; cancel.note_progress();
                registry.launch(
                    &app.path,
                    &[&item.path],
                    cancel,
                    &mut flea::app_scope::Batch::default(),
                )?;
                // OpenWith.html rule 1: the dialog is the one place a default is written, and it is
                // written after the launch so a launcher that refuses outright leaves nothing behind.
                // The file is already open by this point, so a failure here says only what failed.
                if field_bool(line, "always") {
                    let mime = menu_registry::content_type(registry, &item.path, cancel)?;
                    // A directory and an unresolvable link both type as inode/*, and making an editor
                    // the desktop's default folder handler is not what ticking this box asks for.
                    if mime.starts_with("inode/") {
                        return Err(format!("Opened it, but {} has no file type to set a default for.", item.path.display()));
                    }
                    if let Err(error) = menu_registry::set_default(registry, &mime, &app.id, cancel) {
                        return Err(format!("Opened it, but the default was not saved: {}.", error.trim_end_matches('.')));
                    }
                }
                Ok(format!(r#""path":"{}""#, escape(&item.path.exact_text())))
            }
            _ => Err("Unknown menu operation.".into()),
        }
    }
    pub(super) fn take_deletion(&mut self, token: usize) -> Result<Arc<super::menudelete::Review>, String> {
        self.deletion.take().filter(|review| token > 0 && review.token == token)
            .ok_or_else(|| DELETE_EXPIRED.into())
    }
    fn check_provider_destination(&self, dest: &Path) -> Result<(), String> {
        let selected = self.provider_destination.as_ref().filter(|selected| selected.path == dest)
            .ok_or("Dropbox account folder changed; reopen the menu.")?;
        selected.current().map_err(|_| "Dropbox account folder changed or disappeared; reopen the menu.")?;
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn handle(&mut self, line: &str, paths: Vec<String>) -> String {
        self.handle_request(line, paths, None, &Registry::default(), &Cancellation::default())
    }
}

// create_new performs collision refusal atomically, including a dangling symlink at the chosen name.
pub fn create_file(parent: &Path, name: &str) -> Result<(PathBuf, super::undo::ItemIdentity), String> {
    create_file_in(parent, name, None)
}

pub(crate) fn create_file_in(parent: &Path, name: &str, expected: Option<(u64, u64)>) -> Result<(PathBuf, super::undo::ItemIdentity), String> {
    if !parent.is_absolute() || !super::ops::valid_name(name) {
        return Err("New File requires an absolute folder and one non-empty filename.".into());
    }
    let path = parent.join(name);
    let held = expected.map(|id| DestDir::open(Selected::opened(&parent.exact_text(), id))).transpose()?;
    if let Some(held) = &held {
        held.stands()?;
    }
    let target = held.as_ref().map(|held| held.at().join(name));
    let file = OpenOptions::new().write(true).create_new(true).open(target.as_deref().unwrap_or(&path))
        .map_err(|e| format!("Could not create {}: {}.", path.display(), crate::error::io_message(&e)))?;
    let meta = file.metadata().map_err(|e| format!("Created {}, but undo cannot remove it: {}.", path.display(), crate::error::io_message(&e)))?;
    Ok((path, super::undo::ItemIdentity::record(&meta)))
}

#[cfg(test)]
#[path = "menu_actions_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "menu_actions_wording_tests.rs"]
mod wording;

#[cfg(test)]
#[path = "menu_archive_tests.rs"]
mod archive_tests;
