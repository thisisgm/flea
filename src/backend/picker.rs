// Picker checks retain reviewed objects; only the application receiving a URI writes its contents.
use flea::bytename::ExactText as _;
use super::opsreq::OpMsg;
use super::trashmanifest::Cancellation;
use super::undo::ItemIdentity;
use crate::error::io_message;
use crate::json::{escape, field_bool, field_str, field_str_array, field_usize};
use std::collections::HashSet;
use std::fs::{File, Metadata, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{sync_channel, Sender, SyncSender, TrySendError};

#[path = "picker_limits.rs"]
mod limits;

#[path = "picker_filter.rs"]
mod filter;
pub use filter::filter_listing;
pub(crate) use filter::FileFilter;

#[path = "picker_looks.rs"]
mod looks;
pub(crate) use looks::folder_first;
use looks::{each, guarded, Row};

const O_PATH: i32 = 0o10000000;

pub struct Picker {
    requests: SyncSender<String>,
    replies: Sender<OpMsg>,
    cancellation: Cancellation,
}
impl Picker {
    pub fn new(replies: Sender<OpMsg>) -> Self {
        let (requests, receiver) = sync_channel::<String>(1);
        let output = replies.clone();
        let cancellation = Cancellation::default();
        let active = cancellation.clone();
        std::thread::spawn(move || {
            let mut state = State::default();
            while let Ok(line) = receiver.recv() {
                if active.check().is_err() { break; }
                let result = state.handle(&line, &active);
                if active.check().is_err() { break; }
                if output.send(OpMsg::Meta { line: response(&line, result) }).is_err() { break; }
            }
        });
        Self { requests, replies, cancellation }
    }
    pub fn request(&mut self, line: String) {
        if field_str(&line, "op").as_deref() == Some("close") {
            self.cancellation.next();
            let _ = self.requests.try_send(line);
            return;
        }
        if let Err(error) = self.requests.try_send(line) {
            let (line, message) = match error {
                TrySendError::Full(line) => (line, "Flea is still checking this item; try again."),
                TrySendError::Disconnected(line) => (line, "The check stopped; open the file chooser again."),
            };
            let _ = self.replies.send(OpMsg::Meta { line: response(&line, Err(message.into())) });
        }
    }
}
impl Drop for Picker {
    fn drop(&mut self) { self.cancellation.next(); }
}

struct Held {
    path: PathBuf,
    file: Option<File>,
    follow: bool,
    target: Option<File>,
    // In place of a handle, what an SMB folder read said of this item.
    listed: Option<Row>,
}
impl Held {
    fn open(path: &Path, follow: bool) -> Result<Self, String> { Self::open_at(path, path, follow) }
    // `at` spells the same item from its folder, held for this check.
    fn open_at(path: &Path, at: &Path, follow: bool) -> Result<Self, String> {
        #[cfg(test)]
        looks::tests::note(path, "open");
        if !path.is_absolute() { return Err("Picker paths must be absolute.".into()); }
        let file = OpenOptions::new().read(true).custom_flags(O_PATH | if follow { 0 } else { crate::oflags::O_NOFOLLOW })
            .open(at).map_err(|error| format!("Could not inspect {}: {}.", path.display(), io_message(&error)))?;
        Ok(Self { path: path.into(), file: Some(file), follow, target: None, listed: None })
    }
    // The bytes and kind of a mark that is still the item chosen.
    fn again(&self, at: &Path, row: Option<&Row>) -> Result<(u64, bool), String> {
        if let Some(was) = &self.listed {
            let now = row.ok_or("Selected item moved or disappeared.")?;
            if (now.inode, now.dir) != (was.inode, was.dir) { return Err("Selected item changed; select it again.".into()); }
            return Ok((now.bytes, now.dir));
        }
        let metadata = self.current_at(at)?;
        let is_dir = match &self.target {
            Some(target) => target_is_dir(target, &self.path)?,
            None => metadata.is_dir(),
        };
        Ok((metadata.len(), is_dir))
    }
    fn current(&self) -> Result<Metadata, String> { self.current_at(&self.path) }
    fn current_at(&self, at: &Path) -> Result<Metadata, String> {
        #[cfg(test)]
        looks::tests::note(&self.path, "look");
        let file = self.file.as_ref().ok_or("Selected item moved or disappeared.")?;
        let before = file.metadata().map_err(|error| io_message(&error))?;
        let now = if self.follow { at.metadata() } else { at.symlink_metadata() }
            .map_err(|_| "Selected item moved or disappeared.".to_string())?;
        if !ItemIdentity::record(&before).same_item(&ItemIdentity::record(&now)) {
            return Err("Selected item changed; select it again.".into());
        }
        if let Some(target) = &self.target {
            let before = target.metadata().map_err(|error| io_message(&error))?;
            let now = at.metadata().map_err(|_| "Selected link target moved or disappeared.".to_string())?;
            if !ItemIdentity::record(&before).same_item(&ItemIdentity::record(&now)) {
                return Err("Selected link target changed; select it again.".into());
            }
        }
        Ok(now)
    }
}
fn target_is_dir(target: &File, path: &Path) -> Result<bool, String> {
    target.metadata().map(|metadata| metadata.is_dir())
        .map_err(|error| format!("Could not inspect {}: {}.", path.display(), io_message(&error)))
}
// A path held for its own kind, with the link's target held beside it when it is one; the metadata is the first check's.
fn open_held(path: &Path, at: &Path, mut open: impl FnMut(&Path, bool) -> Result<Held, String>) -> Result<(Held, Metadata), String> {
    let mut held = open(path, false)?;
    let first = held.current_at(at)?;
    if first.file_type().is_symlink() {
        held.target = open(path, true)?.file;
    }
    Ok((held, first))
}
// The kind of what a mark or save target points at, worded without the path prefix target_is_dir adds.
fn held_is_dir(held: &Held, metadata: &Metadata) -> Result<bool, String> {
    match &held.target {
        Some(target) => target.metadata().map(|target| target.is_dir()).map_err(|error| io_message(&error)),
        None => Ok(metadata.is_dir()),
    }
}
fn inspect_added_path(path: &Path, at: &Path, open: impl FnMut(&Path, bool) -> Result<Held, String>) -> Result<(Held, u64, bool), String> {
    let (held, first) = open_held(path, at, open)?;
    let is_dir = match &held.target {
        Some(target) => target_is_dir(target, path)?,
        None => first.is_dir(),
    };
    Ok((held, first.len(), is_dir))
}
fn look_added(path: &Path, at: &Path, row: Option<&Row>) -> Result<(Held, u64, bool), String> {
    let Some(row) = row else {
        return inspect_added_path(path, at, |path, follow| Held::open_at(path, at, follow));
    };
    Ok((Held { path: path.into(), file: None, follow: false, target: None, listed: Some(*row) }, row.bytes, row.dir))
}
#[derive(Clone)]
struct SaveReview {
    id: usize,
    folder: Arc<Held>,
    path: PathBuf,
    target: Option<Arc<Held>>,
}
#[derive(Default)]
struct State {
    marks: Vec<Arc<Held>>,
    save: Option<SaveReview>,
}
impl State {
    // Sample input: {"c":"picker","op":"mark","id":1,"path":"/tmp/photo.png","multiple":true}.
    fn handle(&mut self, line: &str, cancel: &Cancellation) -> Result<String, String> {
        cancel.check()?;
        let id = field_usize(line, "id").filter(|id| *id > 0).ok_or("Picker request has no identity.")?;
        match field_str(line, "op").as_deref() {
            Some("mark") => {
                let path = flea::bytename::exact(field_str(line, "path").unwrap_or_default());
                let mut marks = self.marks.clone();
                if let Some(index) = marks.iter().position(|item| item.path == path) {
                    marks.remove(index);
                    return self.valid_marks(marks, None, cancel);
                }
                if !path.is_absolute() { return Err("Picker paths must be absolute.".into()); }
                let (held, bytes, is_dir) = each(std::slice::from_ref(&path), cancel, |path, at, row| look_added(path, at, row))?.remove(0)?;
                if is_dir != field_bool(line, "directory") { return Err("This item is not the requested file type.".into()); }
                if !field_bool(line, "multiple") { marks.clear(); }
                self.valid_marks(marks, Some((Arc::new(held), bytes)), cancel)
            }
            Some("select") => {
                let paths: Vec<PathBuf> = field_str_array(line, "paths")
                    .into_iter()
                    .map(flea::bytename::exact)
                    .collect();
                let directory = field_bool(line, "directory");
                self.select(&paths, directory, cancel)
            }
            Some("validate") => self.valid_marks(self.marks.clone(), None, cancel),
            Some("save") => {
                self.save = None;
                let path = flea::bytename::exact(field_str(line, "folder").unwrap_or_default());
                let name = field_str(line, "name").unwrap_or_default();
                if let Some(refusal) = super::ops::name_refusal_sentence(&name) { return Err(refusal); }
                let review = guarded(&path.join(&name), move |answered| {
                    let folder = Held::open(&path, true)?;
                    answered();
                    if !folder.current()?.is_dir() { return Err("The selected save location is not a folder.".into()); }
                    let path = path.join(name);
                    let found = path.symlink_metadata();
                    answered();
                    let target = match found {
                        Ok(_) => {
                            let (held, metadata) = open_held(&path, &path, |path, follow| {
                                let held = Held::open(path, follow);
                                answered();
                                held
                            })?;
                            if held_is_dir(&held, &metadata)? { return Err("A folder has this name; choose another name.".into()); }
                            Some(held)
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                        Err(error) => {
                            return Err(format!(
                                "Could not inspect output location: {}.",
                                io_message(&error)
                            ))
                        }
                    };
                    if let Some(target) = &target {
                        target.current()?;
                    }
                    Ok(SaveReview { id, folder: Arc::new(folder), path, target: target.map(Arc::new) })
                })?;
                let result = format!(
                    r#""review":{},"path":"{}","collision":{}"#,
                    id,
                    escape(&review.path.exact_text()),
                    review.target.is_some()
                );
                self.save = Some(review);
                Ok(result)
            }
            Some("review") => {
                let review = self.save.as_ref().filter(|review| Some(review.id) == field_usize(line, "review"))
                    .ok_or("The save location changed; review it again.")?.clone();
                guarded(&review.path.clone(), move |answered| {
                    review.folder.current()?;
                    answered();
                    if let Some(target) = &review.target {
                        target.current()?;
                    } else {
                        match review.path.symlink_metadata() {
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                            Ok(_) => {
                                return Err(
                                    "An item with this name just appeared there; review it again."
                                        .into(),
                                )
                            }
                            Err(error) => {
                                return Err(format!(
                                    "Could not inspect output location: {}.",
                                    io_message(&error)
                                ))
                            }
                        }
                    }
                    Ok(format!(
                        r#""path":"{}","collision":{}"#,
                        escape(&review.path.exact_text()),
                        review.target.is_some()
                    ))
                })
            }
            _ => Err("Unknown picker check.".into()),
        }
    }
    fn select(&mut self, paths: &[PathBuf], directory: bool, cancel: &Cancellation) -> Result<String, String> {
        if paths.iter().any(|path| !path.is_absolute()) { return Err("Picker paths must be absolute.".into()); }
        self.check_budget(paths, directory, cancel)?;
        let wanted: HashSet<_> = paths.iter().collect();
        let kept: Vec<_> = self.marks.iter().filter(|held| wanted.contains(&held.path)).cloned().collect();
        let mut marks = Vec::with_capacity(paths.len());
        for (held, now) in kept.iter().zip(each(&kept, cancel, |held, at, row| held.again(at, row))?) {
            let (bytes, is_dir) = now?;
            if is_dir == directory { marks.push((Arc::clone(held), bytes)); }
        }
        let mut seen: HashSet<_> = self.marks.iter().map(|held| &held.path).collect();
        let fresh: Vec<_> = paths.iter().filter(|path| seen.insert(path)).cloned().collect();
        let mut skipped = Vec::new();
        for (path, found) in fresh.iter().zip(each(&fresh, cancel, |path, at, row| look_added(path, at, row))?) {
            match found {
                Ok((held, bytes, is_dir)) => if is_dir == directory { marks.push((Arc::new(held), bytes)); },
                Err(error) => {
                    let prefix = format!("Could not inspect {}: ", path.display());
                    // The picker joins this clause into its own sentence, so it carries neither the prefix nor the closing period.
                    let why = error
                        .strip_prefix(&prefix)
                        .unwrap_or(&error)
                        .trim_end_matches('.');
                    skipped.push(format!(
                        r#"{{"path":"{}","why":"{}"}}"#,
                        escape(&path.exact_text()),
                        escape(why)
                    ));
                }
            }
        }
        Ok(format!(r#"{},"skipped":[{}]"#, self.keep(marks, 0), skipped.join(",")))
    }
    fn check_budget(&self, paths: &[PathBuf], directory: bool, cancel: &Cancellation) -> Result<(), String> {
        limits::raise_soft_to_hard();
        let soft = limits::soft_limit()?;
        let budget = soft.saturating_sub(limits::DESCRIPTOR_RESERVE);
        let mut descriptors: usize = self.marks.iter().map(|held| if held.target.is_some() { limits::SYMLINK_DESCRIPTORS } else { 1 }).sum();
        let mut seen: HashSet<_> = self.marks.iter().map(|held| &held.path).collect();
        let fresh: Vec<_> = paths.iter().filter(|path| seen.insert(path)).collect();
        // Only a choice that could pass the limit, were it all links, is looked at before the first open.
        if descriptors.saturating_add(fresh.len().saturating_mul(limits::SYMLINK_DESCRIPTORS)) <= budget { return Ok(()); }
        let fresh: Vec<PathBuf> = fresh.into_iter().cloned().collect();
        let kinds = each(&fresh, cancel, |_, at, row| match row {
            Some(row) => Some((false, row.dir)),
            None => at.symlink_metadata().ok().map(|metadata| (metadata.is_symlink(), metadata.is_dir())),
        })?;
        for (is_link, is_dir) in kinds.into_iter().flatten() {
            if is_link {
                descriptors = descriptors.saturating_add(limits::SYMLINK_DESCRIPTORS);
            } else if is_dir == directory {
                descriptors = descriptors.saturating_add(1);
            }
        }
        if descriptors > budget {
            let count = paths.iter().collect::<HashSet<_>>().len();
            return Err(format!("Cannot select {} items. The file chooser takes at most {}.", count, budget));
        }
        Ok(())
    }
    // Looks again at marks chosen earlier; one just added was looked at in this same check.
    fn valid_marks(&mut self, marks: Vec<Arc<Held>>, added: Option<(Arc<Held>, u64)>, cancel: &Cancellation) -> Result<String, String> {
        let now = each(&marks, cancel, |held, at, row| held.again(at, row))?;
        let count = marks.len();
        let mut valid: Vec<_> = marks.into_iter().zip(now).filter_map(|(held, now)| Some((held, now.ok()?.0))).collect();
        let missing = count - valid.len();
        valid.extend(added);
        Ok(self.keep(valid, missing))
    }
    fn keep(&mut self, marks: Vec<(Arc<Held>, u64)>, missing: usize) -> String {
        let rows: Vec<_> = marks.iter()
            .map(|(held, bytes)| format!(r#"{{"path":"{}","bytes":{}}}"#, escape(&held.path.exact_text()), bytes)).collect();
        self.marks = marks.into_iter().map(|(held, _)| held).collect();
        format!(r#""marks":[{}],"removed":{}"#, rows.join(","), missing)
    }
}
fn response(line: &str, result: Result<String, String>) -> String {
    let id = field_usize(line, "id").unwrap_or(0);
    let op = field_str(line, "op").unwrap_or_default();
    let body = match result {
        Ok(fields) => format!(r#""ok":true,{}"#, fields),
        Err(error) => format!(r#""ok":false,"error":"{}""#, escape(&error)),
    };
    format!(r#"{{"t":"picker","id":{},"op":"{}",{}}}"#, id, escape(&op), body)
}

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "picker_wording_tests.rs"]
mod wording;
