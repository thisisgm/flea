// GIO owns the shared Trash store; this worker owns only a listing and a reviewed confirmation.
use crate::backend::opsreq::OpMsg;
use crate::backend::trashdelete::Reviewed;
use crate::backend::trashmanifest::{Cancellation, Manifest, Op, Outcome, Refusal};
use crate::json::{escape, field_bool, field_str, field_usize};
use flea::bytename::ExactText as _;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::thread;
use std::time::Instant;
#[cfg(test)]
use std::time::Duration;

mod job;
mod details;
mod listing;
mod session;
use listing::{attribute, gio, list, listed_uris, same_items};
#[cfg(test)]
use listing::{answer, list_with, listed, newest_first, parse_dates, parse_list, unescape};
mod restore;
mod sweep;
mod topdir;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod together_tests;
pub(crate) use job::request;
#[cfg(test)]
use job::delete_confirmed;

// What a request answers when it fails: the stale flag is read from the variant, never from the sentence.
enum Failure {
    Stale(Refusal),
    Said(String),
}
impl Failure {
    fn shown(&self) -> String {
        match self {
            Self::Stale(refusal) => refusal.shown(),
            Self::Said(text) => text.clone(),
        }
    }
}
impl From<String> for Failure {
    fn from(text: String) -> Self { Self::Said(text) }
}
impl From<&str> for Failure {
    fn from(text: &str) -> Self { Self::Said(text.into()) }
}
impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self { Self::Said(refusal.shown()) }
}
// A review record that does not read back is the Trash changing under the review, so it is refused as that.
fn damaged(detail: &str) -> Refusal {
    Refusal::changed(detail).logged()
}
// What GIO said and what Flea could not do with it stay in the log; a person reads one sentence.
fn unreadable(detail: impl Into<String>) -> Refusal {
    Refusal::new(Outcome::Unreadable, detail).logged()
}
fn selection_changed(detail: impl Into<String>) -> Refusal {
    Refusal::new(Outcome::SelectionChanged, detail).logged()
}
// True when the ask was to select; false once an action had begun.
fn indistinct(selecting: bool) -> Refusal {
    Refusal::new(Outcome::Indistinct(selecting), "The Trash provider did not report a stable item identity.").logged()
}
fn unchecked(op: Op) -> Refusal {
    Refusal::new(Outcome::Unchecked(op), "The backing identity for the Trash item is unavailable.").logged()
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    uri: String,
    original: String,
}
#[derive(Clone, Debug)]
struct Detail {
    item: Item,
    size: u64,
    deleted: String,
    identity: String,
    directory: bool,
    icon: String,
    backing: Option<Reviewed>,
}
struct Confirmation {
    token: usize,
    items: Manifest,
    trees: Manifest,
    listing: Vec<Item>,
    targets: Manifest,
    count: usize,
    nodes: usize,
    all: bool,
    sweep: sweep::Sweep,
}
struct Selection {
    token: usize,
    items: Manifest,
}
struct Session {
    items: Vec<Item>,
    confirmation: Option<Confirmation>,
    selection: Option<Selection>,
    next_token: usize,
    cancellation: Cancellation,
    scratch: PathBuf,
    job: Option<job::Progress>,
    // Mounts the loop holds slow writes on, with the mount table they were read from, so restore and delete wait for them.
    pending: Vec<PathBuf>,
    body: String,
}
impl Default for Session {
    fn default() -> Self {
        Self { items: Vec::new(), confirmation: None, selection: None, next_token: 0,
            cancellation: Cancellation::default(), scratch: std::env::temp_dir(), job: None, pending: Vec::new(), body: String::new() }
    }
}

type BrowserRequest = (String, Cancellation, Vec<PathBuf>, String, Option<job::Progress>);
pub struct TrashBrowser {
    tx: Sender<BrowserRequest>,
    cancellation: Cancellation,
}
impl TrashBrowser {
    pub fn new(replies: Sender<OpMsg>) -> Self {
        let (tx, rx) = channel::<BrowserRequest>();
        thread::spawn(move || {
            let mut session = Session::default();
            for (request, cancellation, pending, body, job) in rx {
                session.cancellation = cancellation;
                session.pending = pending;
                session.body = body;
                session.job = job;
                if let Some(progress) = &session.job {
                    let count = session.confirmation.as_ref().filter(|c| Some(c.token) == field_usize(&request, "token")).map(|c| c.count).unwrap_or(0);
                    progress.count.set(count);
                    progress.nodes.set(session.confirmation.as_ref().filter(|c| Some(c.token) == field_usize(&request, "token")).map(|c| c.nodes).unwrap_or(0));
                    progress.sample("checking", 0, 0, None, true);
                }
                let line = session.handle(&request);
                let message = match session.job.take() {
                    Some(progress) => progress.finish(line, session.cancellation.check().is_err()),
                    None => OpMsg::Meta { line },
                };
                if replies.send(message).is_err() { break; }
            }
        });
        Self { tx, cancellation: Cancellation::default() }
    }
}
impl Drop for TrashBrowser {
    fn drop(&mut self) { self.cancellation.next(); }
}

fn detail(item: &Item) -> Result<Detail, Refusal> {
    if item.uri.starts_with(super::topdirtrash::PREFIX) {
        return topdir::detail(item);
    }
    let text = gio(&["info", "--nofollow-symlinks", "--attributes=standard::size,standard::type,trash::deletion-date,id::file,id::filesystem,standard::icon,standard::target-uri", &item.uri])?;
    detail_text(item, &text)
}
fn detail_text(item: &Item, text: &str) -> Result<Detail, Refusal> {
    let size = attribute(text, "standard::size")
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| unreadable("The Trash helper did not report the item's size."))?;
    let identity = match (
        attribute(text, "id::filesystem"),
        attribute(text, "id::file"),
    ) {
        (Some(fs), Some(file)) if !fs.is_empty() && !file.is_empty() => format!("{}:{}", fs, file),
        _ => String::new(),
    };
    let backing = attribute(text, "standard::target-uri")
        .and_then(|uri| uri.strip_prefix("file://"))
        .and_then(|path| {
            Reviewed::inspect(
                PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(crate::paths::percent_decode_bytes(path))),
                attribute(text, "id::file").unwrap_or(""),
            )
            .ok()
        });
    Ok(Detail {
        backing,
        item: item.clone(),
        size,
        deleted: attribute(text, "trash::deletion-date")
            .unwrap_or("")
            .into(),
        identity,
        directory: attribute(text, "standard::type") == Some("2"),
        icon: attribute(text, "standard::icon")
            .unwrap_or("")
            .split(", ")
            .next()
            .unwrap_or("")
            .into(),
    })
}
fn row(item: &Detail) -> String {
    format!(
        r#"{{"uri":"{}","original":"{}","size":{},"deleted":"{}","directory":{},"icon":"{}","identity":"{}"}}"#,
        escape(&item.item.uri),
        escape(&item.item.original),
        item.size,
        escape(&item.deleted),
        item.directory,
        escape(&item.icon),
        escape(&selection_identity(item))
    )
}

fn thumbnail(item: &Detail) -> String {
    if !item.directory && item.icon.starts_with("image-")
        && let Some(backing) = &item.backing
            && let Some((path, mtime)) = backing.thumbnail() {
                return format!(r#"{{"path":"{}","provider":"{}","identity":"{}","mtime":{}}}"#,
                    escape(&path.exact_text()), escape(&backing.provider_identity()),
                    escape(&backing.selection_identity()), mtime);
            }
    "null".into()
}

fn selection_identity(item: &Detail) -> String {
    format!(r#"["{}","{}",{},"{}","{}","{}"]"#,
        escape(&item.item.uri), escape(&item.item.original), item.size,
        escape(&item.deleted), escape(&item.identity),
        escape(&item.backing.as_ref().map(Reviewed::selection_identity).unwrap_or_default()))
}

// A window or a validity check asks this without refusing anything, so only the refusal below logs.
fn selection_current(item: &Detail, expected: &str) -> bool {
    !(expected.is_empty() || item.identity.is_empty() || selection_identity(item) != expected)
}
fn require_selected_identity(item: &Detail, expected: &str) -> Result<(), Refusal> {
    if !selection_current(item, expected) {
        return Err(selection_changed(format!("Trash selection changed for {}.", item.item.uri)));
    }
    Ok(())
}

fn record_text(bytes: Vec<u8>) -> Result<String, Refusal> {
    String::from_utf8(bytes).map_err(|_| damaged("Invalid text in Trash review."))
}
fn record_item(text: &str) -> Result<Item, Refusal> {
    Ok(Item { uri: field_str(text, "uri").ok_or_else(|| damaged("Missing reviewed Trash URI."))?,
        original: field_str(text, "original").ok_or_else(|| damaged("Missing reviewed original path."))? })
}
fn save_detail(item: &Detail) -> Result<String, Refusal> {
    let mut text = row(item);
    text.pop();
    text.push_str(&format!(r#","providerIdentity":"{}","backing":"{}"}}"#,
        escape(&item.identity), escape(&item.backing.as_ref().ok_or_else(|| damaged("Missing Trash backing review."))?.saved()?)));
    Ok(text)
}
fn load_detail(text: &str, trees: &Manifest) -> Result<Detail, Refusal> {
    Ok(Detail {
        item: record_item(text)?,
        size: field_usize(text, "size").ok_or_else(|| damaged("Missing reviewed Trash size."))? as u64,
        deleted: field_str(text, "deleted").unwrap_or_default(),
        identity: field_str(text, "providerIdentity").ok_or_else(|| damaged("Missing reviewed provider identity."))?,
        directory: field_bool(text, "directory"),
        icon: field_str(text, "icon").unwrap_or_default(),
        backing: Some(Reviewed::from_saved(&field_str(text, "backing").ok_or_else(|| damaged("Missing Trash backing review."))?, trees)?),
    })
}
fn failure(item: &Item, expected: &str, error: &str) -> String {
    format!(r#"{{"uri":"{}","name":"{}","identity":"{}","error":"{}"}}"#,
        escape(&item.uri), escape(flea::bytename::display(&item.original).rsplit('/').next().unwrap_or("")), escape(expected), escape(error))
}
// Purge once on request exit, including a partial restore that stops on an unreadable target record.
struct ThumbnailPurge(Vec<String>);
impl ThumbnailPurge {
    fn record(&mut self, reviewed: &Reviewed, result: &Result<(), Refusal>) {
        if let Some(uri) = reviewed.departed_uri(result) { self.0.push(uri); }
    }
}
impl Drop for ThumbnailPurge {
    fn drop(&mut self) { super::trashthumbcache::purge(&self.0); }
}
#[cfg(test)]
fn delete_one(item: &Detail, recovery: &Result<PathBuf, String>, thumbnails: &mut ThumbnailPurge) -> Result<(), String> {
    let reviewed = item.backing.as_ref().ok_or_else(|| unchecked(Op::Delete).shown())?;
    let result = reviewed.delete(recovery.as_ref().map_err(Clone::clone)?);
    thumbnails.record(reviewed, &result);
    result.map_err(String::from)
}
// A record that will not read back fails its own item, so items already deleted stay counted; a record with no readable uri gets an empty one.
fn unread(item: Option<Item>) -> String {
    let item = item.unwrap_or(Item { uri: String::new(), original: String::new() });
    failure(&item, "", "One Trash record could not be read, so that item was left in place.")
}
fn unread_many(count: usize) -> String {
    if count == 1 { return unread(None); }
    failure(&Item { uri: String::new(), original: String::new() }, "", &format!("{count} Trash records could not be read, so those items were left in place."))
}
// Prepare appends one item per target in target order and fails whole on any error, so item `reached` is target `reached`; past a damaged frame targets are read backward and the stretch between is counted.
fn left_unread(confirmation: &Confirmation, reached: usize) -> (Vec<String>, usize) {
    let left = confirmation.count.saturating_sub(reached).max(1);
    let (mut rows, mut unnamed, mut offset) = (Vec::new(), 0, 0);
    let name = |bytes: Vec<u8>, rows: &mut Vec<String>, unnamed: &mut usize| match record_text(bytes).ok().and_then(|text| record_item(&text).ok()) {
        Some(item) => rows.push(unread(Some(item))),
        None => *unnamed += 1,
    };
    let records = confirmation.targets.records();
    let mut index = 0;
    while let Ok(Some(bytes)) = records.next(&mut offset) {
        if index >= reached { name(bytes, &mut rows, &mut unnamed); }
        index += 1;
    }
    let mut back = records.end();
    if offset != back {
        let mut from_end = confirmation.count;
        while back > offset {
            let Ok(Some(bytes)) = records.previous(&mut back) else { break };
            from_end = from_end.saturating_sub(1);
            if from_end >= reached { name(bytes, &mut rows, &mut unnamed); }
        }
    }
    unnamed += left.saturating_sub(rows.len() + unnamed);
    if unnamed > 0 { rows.push(unread_many(unnamed)); }
    (rows, left)
}
fn surviving_identity(item: &Detail) -> String {
    if let Ok(current) = detail(&item.item)
        && let (Some(old), Some(new)) = (&item.backing, &current.backing)
            && old.same_item(new) { return selection_identity(&current); }
    selection_identity(item)
}

#[cfg(test)]
mod refusal_tests;
#[cfg(test)]
#[path = "trashbrowse/thumbnail_tests.rs"]
mod thumbnail_tests;
#[cfg(test)]
#[path = "trashbrowse/tests.rs"]
mod tests;
