// One undo history for every Flea window; see AGENTS.md "Write operations and the undo journal".
use super::undorebase::RebaseMap;
use super::undostage::{read, Read, Staged};
use crate::backend::manifestdir::current_uid;
use crate::backend::redo::{Folders, Ran, Replay};
use crate::backend::undo::{Entry, ItemIdentity, Step, DEPTH};
use crate::error::FleaError;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

// A closed stderr pipe must never unwind publication or detach its journal history.
fn diagnostic(message: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr().lock(), "flea: {message}");
}

// Past twice the largest benched tree in manifest bytes the file is foreign, as copymanifest refuses its stream.
pub(crate) const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
// The redo stack is unbounded in memory, but a file without a cap is not, so it caps here.
const MAX_REDOS: usize = 50;
pub(crate) const JOURNAL_FILE: &str = "undo-journal";
const LOCK_FILE: &str = "undo-journal.lock";
const DIR_MODE: u32 = 0o700;

#[derive(Clone, Debug)]
pub(crate) struct Shared {
    dir: PathBuf,
    // Set when this handle's last lock attempt timed out behind another holder, so its caller retries instead of detaching.
    contended: std::cell::Cell<bool>,
}

impl Shared {
    // FLEA_UNDO_DIR isolates one test run when set; otherwise the session dir under XDG_RUNTIME_DIR.
    pub(crate) fn from_env() -> Option<Shared> {
        if let Some(dir) = crate::userfile::env_dir("FLEA_UNDO_DIR") {
            return Self::at(dir);
        }
        let runtime = crate::userfile::env_dir("XDG_RUNTIME_DIR")?;
        Self::at(runtime.join("flea"))
    }

    // Tests take their directories as arguments, never a process-wide variable another test reads.
    pub(crate) fn at(dir: PathBuf) -> Option<Shared> {
        match validate_dir(&dir) {
            Ok(()) => Some(Shared {
                dir,
                contended: Default::default(),
            }),
            Err(msg) => {
                diagnostic(format_args!("{}", msg));
                None
            }
        }
    }

    fn journal_path(&self) -> PathBuf {
        self.dir.join(JOURNAL_FILE)
    }

    fn lock_path(&self) -> PathBuf {
        self.dir.join(LOCK_FILE)
    }

    pub(crate) fn contended(&self) -> bool {
        self.contended.get()
    }
}

// Created owner-only and re-read rather than trusted, so a planted symlink loses like manifestdir.
fn validate_dir(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err("the shared undo directory is empty, so undo stays in this process".to_string());
    }
    match dir.symlink_metadata() {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::DirBuilder::new().recursive(true).mode(DIR_MODE).create(dir).map_err(|e| {
                format!("{} could not be created, so undo stays in this process ({:?})", dir.display(), e.kind())
            })?;
        }
        Err(e) => {
            return Err(format!("{} could not be read, so undo stays in this process ({:?})", dir.display(), e.kind()))
        }
    }
    let meta = dir.symlink_metadata().map_err(|e| {
        format!("{} could not be re-read, so undo stays in this process ({:?})", dir.display(), e.kind())
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symbolic link, so undo stays in this process", dir.display()));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a directory, so undo stays in this process", dir.display()));
    }
    if meta.uid() != current_uid() {
        return Err(format!("{} is not owned by this user, so undo stays in this process", dir.display()));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!("{} is accessible to group or others, so undo stays in this process", dir.display()));
    }
    Ok(())
}

#[path = "undosharelock.rs"]
mod sharelock;
use sharelock::lock;
#[path = "undoclaims.rs"]
mod claims;

// A stored Err replay answers its error when taken, exactly as the in-memory pop answers it.
pub(crate) enum StoredRedo {
    Ok(Replay),
    Err(FleaError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClaimOrder {
    pub(crate) generation: u64,
    pub(crate) sequence: u64,
}

pub(crate) struct Doc {
    pub undo: Vec<Entry>,
    pub redo: Vec<StoredRedo>,
    // Counts new operations and Redos; overlapping Undo claims must each keep their Redo.
    pub push_gen: u64,
    // Job offers expire on claims and replay publication as well as new pushes.
    pub job_gen: u64,
}

pub(crate) enum PushResult { Stored, TooBig }

fn empty_doc() -> Doc {
    Doc {
        undo: Vec::new(),
        redo: Vec::new(),
        push_gen: 0,
        job_gen: 0,
    }
}

// An existing file this reader cannot understand stays owned by its original writer.
fn ignored(_shared: &Shared) -> Result<Staged, ()> {
    Err(())
}

// One read and one pass, `map` applied; anything but a readable journal of our version is Err, so its writer keeps it.
fn load(shared: &Shared, map: &RebaseMap) -> Result<Staged, ()> {
    let path = shared.journal_path();
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Staged::new(&empty_doc())),
        Err(e) => {
            diagnostic(format_args!("the shared undo journal could not be read ({:?}), so it was ignored", e.kind()));
            return ignored(shared);
        }
    };
    if meta.file_type().is_symlink() {
        diagnostic(format_args!("the shared undo journal is a symbolic link, so it was ignored"));
        return ignored(shared);
    }
    if !meta.is_file() {
        diagnostic(format_args!("the shared undo journal is not a regular file, so it was ignored"));
        return ignored(shared);
    }
    if meta.uid() != current_uid() {
        diagnostic(format_args!("the shared undo journal is not owned by this user, so it was ignored"));
        return ignored(shared);
    }
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(e) => {
            diagnostic(format_args!("the shared undo journal could not be read ({:?}), so it was ignored", e.kind()));
            return ignored(shared);
        }
    };
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_FILE_BYTES) as usize + 1);
    use std::io::Read as _;
    if file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).is_err() {
        diagnostic(format_args!("the shared undo journal could not be read, so it was ignored"));
        return ignored(shared);
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        diagnostic(format_args!("the shared undo journal is oversized, so it was ignored"));
        return ignored(shared);
    }
    #[cfg(test)]
    super::undoprobe::read(bytes.len());
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            diagnostic(format_args!("the shared undo journal is not valid UTF-8, so it was ignored"));
            return ignored(shared);
        }
    };
    // Bytes this writer rendered need no parse; an older version, another spelling and damage take the parse and its answer.
    let mut staged = match Staged::over(text, map) {
        Ok(staged) => staged,
        Err(text) => match read(&text) {
            Read::Doc(mut doc) => {
                rebase_doc(&mut doc, map);
                Staged::new(&doc)
            }
            Read::Newer => return Err(()),
            Read::Malformed => {
                diagnostic(format_args!("the shared undo journal is malformed, so it was ignored"));
                return Err(());
            }
        },
    };
    claims::load(&shared.dir, &meta, &mut staged);
    Ok(staged)
}

// Exclusive temp plus rename last, so a reader sees a complete file or none at all.
fn store(shared: &Shared, staged: &Staged) -> Result<(), String> {
    let dest = shared.journal_path();
    let tmp = shared.dir.join(format!("{}.{}.tmp", JOURNAL_FILE, std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW)
        .open(&tmp)
        .map_err(|e| format!("the shared undo journal could not be written ({:?})", e.kind()))?;
    if staged.write_to(&mut file).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return Err("the undo history could not be saved".to_string());
    }
    std::fs::rename(&tmp, &dest)
        .map_err(|e| format!("the shared undo journal could not be published ({:?})", e.kind()))?;
    claims::store(&shared.dir, &file, staged);
    Ok(())
}

// One walk of the document for the whole batch of moves, however many there are.
fn rebase_doc(doc: &mut Doc, map: &RebaseMap) {
    if map.is_empty() {
        return;
    }
    for entry in &mut doc.undo {
        entry.rebase_with(&mut |identity| map.moved(identity));
    }
    for stored in &mut doc.redo {
        if let StoredRedo::Ok(replay) = stored {
            replay.rebase_with(&mut |identity| map.moved(identity), &mut |identity| map.item(identity));
        }
    }
}

// Trims by the sizes of the pieces; false when the newest record alone is over the cap.
fn trimmed_to_fit(staged: &mut Staged) -> bool {
    staged.trim_to(MAX_FILE_BYTES);
    staged.fits(MAX_FILE_BYTES)
}

pub(crate) fn push_entry(shared: &Shared, entry: &Entry) -> Result<PushResult, ()> {
    push_entry_generation(shared, entry).map(|(result, _)| result)
}

pub(crate) fn push_entry_generation(
    shared: &Shared,
    entry: &Entry,
) -> Result<(PushResult, Option<u64>), ()> {
    if entry.steps.is_empty() {
        return Ok((PushResult::Stored, None));
    }
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let map = RebaseMap::new(entry.steps.iter().filter_map(|step| match step {
        Step::Moved { before, after, .. } => Some((before, after)),
        _ => None,
    }));
    // A newer file is unavailable, never rewritten: the caller falls back to memory.
    let mut staged = load(shared, &map)?;
    staged.push_undo(entry, DEPTH);
    staged.clear_redo();
    staged.push_gen = staged.push_gen.wrapping_add(1);
    staged.job_gen = staged.job_gen.wrapping_add(1);
    if !trimmed_to_fit(&mut staged) {
        return Ok((PushResult::TooBig, None));
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok((PushResult::Stored, Some(staged.job_gen)))
}

// Every nonce the doc still names, so a journal drops handles for entries it no longer holds.
pub(crate) fn live_nonces(shared: &Shared) -> Option<std::collections::HashSet<u64>> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg))).ok()?;
    Some(load(shared, &RebaseMap::unmoved()).ok()?.live_nonces())
}

// One locked read-modify-write pops the newest entry; the generation lets finish drop a stale replay.
#[cfg(test)]
pub(crate) fn claim_undo(shared: &Shared) -> Result<Option<(Entry, u64)>, ()> {
    claim_undo_matching(shared, None).map(|claim| claim.map(|(entry, order)| (entry, order.generation)))
}

pub(crate) fn claim_undo_matching(
    shared: &Shared,
    token: Option<&super::undo::UndoToken>,
) -> Result<Option<(Entry, ClaimOrder)>, ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::unmoved())?;
    if token.is_some_and(|key| key.generation != Some(staged.job_gen)) {
        return Ok(None);
    }
    let claimed = staged.newest_undo()?;
    if token.is_some_and(|key| claimed.as_ref() != Some(&key.entry)) {
        return Ok(None);
    }
    let Some(entry) = claimed else { return Ok(None) };
    staged.job_gen = staged.job_gen.wrapping_add(1);
    let order = staged.drop_newest_undo().unwrap_or(ClaimOrder {
        generation: staged.push_gen,
        sequence: staged.job_gen,
    });
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(Some((entry, order)))
}

// A replay lands only if neither a fresh operation nor a Redo added an entry since claim.
pub(crate) fn finish_undone(shared: &Shared, undone: Option<(Entry, Folders)>, changes: &[(ItemIdentity, ItemIdentity)], claimed_gen: u64) -> Result<(), ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::new(changes.iter().map(|(old, new)| (old, new))))?;
    if let Some((entry, folders)) = undone
        && staged.push_gen == claimed_gen {
            match Replay::capture(entry, folders) {
                Some(Ok(replay)) => staged.push_redo(&StoredRedo::Ok(replay), MAX_REDOS),
                Some(Err(error)) => staged.push_redo(&StoredRedo::Err(error), MAX_REDOS),
                None => {}
            }
        }
    if !trimmed_to_fit(&mut staged) && staged.drop_newest_redo() {
        // The replay alone overflowed; keep history without it rather than publishing oversize.
        staged.trim_to(MAX_FILE_BYTES);
    }
    if !staged.fits(MAX_FILE_BYTES) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(())
}

// Returns a refused Undo at its place among concurrent claims. A push or Redo makes the claim stale.
pub(crate) fn put_back(shared: &Shared, left: Option<&Entry>, changes: &[(ItemIdentity, ItemIdentity)], order: ClaimOrder) -> Result<bool, ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::new(changes.iter().map(|(old, new)| (old, new))))?;
    let left = left.filter(|_| staged.push_gen == order.generation);
    if let Some(entry) = left {
        staged.return_undo(entry, order, DEPTH);
        staged.job_gen = staged.job_gen.wrapping_add(1);
    }
    if !trimmed_to_fit(&mut staged) {
        return Ok(false);
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(left.is_some() && staged.kept_claim(order))
}

// One constructor for every redo refusal, so the two sentences stay byte-identical.
fn redo_error(msg: &str) -> FleaError {
    FleaError { where_: "redo".into(), path: String::new(), msg: msg.into() }
}

pub(crate) fn redo_info(shared: &Shared) -> Result<(String, usize), FleaError> {
    let _guard = lock(shared).map_err(|msg| {
        diagnostic(format_args!("{}", msg));
        redo_error("the undo history could not be read")
    })?;
    let newest = load(shared, &RebaseMap::unmoved()).and_then(|staged| staged.newest_redo());
    match newest.map_err(|()| redo_error("the undo history could not be read"))? {
        Some(StoredRedo::Ok(replay)) => Ok((replay.op().to_string(), replay.len())),
        Some(StoredRedo::Err(error)) => {
            Err(FleaError { where_: "redo".into(), path: error.path, msg: error.msg })
        }
        None => Err(redo_error("there is nothing to redo")),
    }
}

pub(crate) fn claim_redo(shared: &Shared) -> Result<Option<StoredRedo>, ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::unmoved())?;
    let claimed = staged.newest_redo()?;
    if claimed.is_some() {
        staged.drop_newest_redo();
        staged.job_gen = staged.job_gen.wrapping_add(1);
        store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    }
    Ok(claimed)
}

// Mirrors Journal::redo's tail: the redone entry rejoins the undo stack, and a failed redo clears it.
pub(crate) fn finish_redone(shared: &Shared, entry: Entry, changes: &[(ItemIdentity, ItemIdentity)], failed: bool) -> Result<(), ()> {
    let _guard = lock(shared).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    let mut staged = load(shared, &RebaseMap::new(changes.iter().map(|(old, new)| (old, new))))?;
    if !entry.steps.is_empty() {
        staged.push_gen = staged.push_gen.wrapping_add(1);
        staged.job_gen = staged.job_gen.wrapping_add(1);
        staged.push_undo(&entry, DEPTH);
    }
    if failed {
        staged.clear_redo();
    }
    if !trimmed_to_fit(&mut staged) {
        return Ok(());
    }
    store(shared, &staged).map_err(|msg| diagnostic(format_args!("{}", msg)))?;
    Ok(())
}

pub(crate) fn redo_newest(slot: &mut Option<Shared>, id: usize, cancel: &std::sync::atomic::AtomicBool,
    tx: &std::sync::mpsc::Sender<super::opsreq::OpMsg>) -> (Result<String, FleaError>, super::undo::Reached) {
    let Some(shared) = slot.clone() else {
        return (Err(redo_error("there is nothing to redo")), Default::default());
    };
    let claimed = match claim_redo(&shared) {
        Ok(claimed) => claimed,
        Err(()) if shared.contended() => {
            return (
                Err(redo_error("the undo history is busy; try again")),
                Default::default(),
            );
        }
        Err(()) => {
            *slot = None;
            return (Err(redo_error("the undo history could not be read")), Default::default());
        }
    };
    let replay = match claimed {
        Some(StoredRedo::Ok(replay)) => replay,
        Some(StoredRedo::Err(error)) => return (Err(error), Default::default()),
        None => return (Err(redo_error("there is nothing to redo")), Default::default()),
    };
    let Ran { mut entry, changes, result, left, mut records } = replay.run(id, cancel, tx);
    records.persist(Some(&shared.dir), &mut entry.steps);
    let failed = result.is_err();
    // The entry moves into the shared doc, so its paths are read before the finish takes it.
    let touched = super::undo::Reached { left, ..super::undo::Reached::of(&entry.steps) };
    let _ = finish_redone(&shared, entry, &changes, failed);
    (result, touched)
}

#[cfg(test)]
#[path = "undoshare_tests.rs"]
mod tests;
