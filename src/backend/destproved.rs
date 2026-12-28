// A job on the server folders its scope was proven on, so no rename on the server moves a read or a write elsewhere.
// A transfer and a duplicate run on the held folders. A job that hands names to other code runs by name and asks here first.
use super::{relayed, DestDir};
use crate::backend::collide::Policy;
use crate::backend::menu_actions::Selected;
use crate::backend::mountinfo::has_trailing_follow;
use crate::backend::opsdispatch::opscope::{Proof, View, MOVED};
use crate::backend::opsreq::{op_err, run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::undo::{list::session, ItemIdentity, Step};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::Arc;

// The closing "/" or "/." that makes the kernel open a path as a folder, which joining a file name would drop.
fn folder_ending(path: &Path) -> &OsStr {
    let bytes = path.as_os_str().as_bytes();
    let mut end = bytes.len();
    while has_trailing_follow(Path::new(OsStr::from_bytes(&bytes[..end]))) {
        end -= 1;
    }
    OsStr::from_bytes(&bytes[end..])
}

// A source below its held folder. None is one no held folder covers; an error is one that is no longer what was held,
// or one spelled as a folder on a server that nobody opened, whose closing "/" would follow a link there.
fn held_source(proof: &Proof, view: &View, path: &Path) -> Result<Option<PathBuf>, ()> {
    if proof.unopened(view, path) {
        return Err(());
    }
    let (Some(parent), Some(leaf)) = (path.parent(), path.file_name()) else { return Ok(None) };
    let ending = folder_ending(path);
    let around = view.get(parent);
    let own = view.get(path).filter(|_| !ending.is_empty());
    if around.is_none() && own.is_none() {
        return Ok(None);
    }
    let mut at = around.map_or(parent, |folder| folder.at()).join(leaf);
    match own {
        // Held as a folder, so its bare name is the same item and a link put there later is never followed.
        Some(folder) => {
            let now = at.symlink_metadata().map_err(drop)?;
            let held = folder.identity().map_err(drop)?;
            if !ItemIdentity::record(&now).same_item(&held) {
                return Err(());
            }
        }
        // Never proven to be a folder, so the kernel still refuses a file that is asked for as one.
        None => at.as_mut_os_string().push(ending),
    }
    Ok(Some(at))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_transfer(
    id: usize, moving: bool, mut paths: Vec<String>, mut dest: PathBuf,
    cancel: Arc<AtomicBool>, tx: Sender<OpMsg>, mut checks: TransferChecks<Policy>, proof: Proof,
) {
    let view = proof.view(&cancel);
    let mut changed = false;
    let mut held = |path: &Path| {
        held_source(&proof, &view, path).unwrap_or_else(|()| {
            changed = true;
            None
        })
    };
    for path in &mut paths {
        if let Some(at) = held(&flea::bytename::view(path.as_str())) {
            *path = at.exact_text().into_owned();
        }
    }
    for item in checks.selection.iter_mut().flatten() {
        if let Some(at) = held(&item.path) {
            item.path = at;
        }
    }
    if changed {
        // A list that names nothing refuses every source as changed.
        checks.selection = Some(Vec::new());
    }
    if view.is_empty() {
        return run_transfer_listed(id, moving, paths, dest, cancel, tx, checks, session());
    }
    if let Some(folder) = view.get(&dest) {
        match &mut checks.destination {
            // The transfer opens the shown folder itself, so it must be the held one; no folder has this identity.
            Some(shown) if !folder.is(shown) => {
                let gone = shown.gone;
                *shown = Selected::opened(&dest.exact_text(), (0, 0));
                shown.gone = gone;
            }
            Some(_) => {}
            None => dest = folder.at().to_path_buf(),
        }
    }
    let folders: Vec<Arc<DestDir>> = view.into_values().collect();
    let spell = |said| folders.iter().fold(said, |said, folder| folder.answer(said));
    let done = relayed(&tx, spell, |inner| {
        run_transfer_listed(id, moving, paths, dest, cancel, inner, checks, session());
    });
    // The done line lets the drive be ejected, so every folder closes before it goes out.
    drop(folders);
    proof.close();
    if let Some(done) = done {
        let _ = tx.send(done);
    }
}

// Duplicates in the held folder and answers under the names the asker knows; every folder is closed again by then.
pub(crate) fn duplicate(
    path: &Path, proof: &Proof, run: impl FnOnce(&Path) -> (Result<PathBuf, FleaError>, Vec<Step>),
) -> (Result<PathBuf, FleaError>, Vec<Step>) {
    let view = proof.view(&AtomicBool::new(false));
    let source = proof.stands().and_then(|()| held_source(proof, &view, path).map_err(|()| MOVED.to_string()));
    let (mut outcome, mut steps) = match source {
        Ok(at) => run(at.as_deref().unwrap_or(path)),
        Err(why) => (Err(op_err("duplicate", &path.exact_text(), &why)), Vec::new()),
    };
    for folder in view.values() {
        folder.respell(&mut steps);
        outcome = outcome.map(|made| super::spelled(&made).into_owned()).map_err(|error| FleaError { msg: folder.say(error.msg), ..error });
    }
    drop(view);
    proof.close();
    (outcome, steps)
}

thread_local! {
    // The proof of the job this thread runs by name, and that job's cancel.
    static RUNNING: RefCell<Option<(Proof, Arc<AtomicBool>)>> = const { RefCell::new(None) };
}

// Ends the job's hold on its folders however the job ends.
struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        release();
        RUNNING.with_borrow_mut(Option::take);
    }
}

// Runs a job that hands names to programs or walks. Its folders stay held, so `steady` can compare each name with them.
pub(crate) fn by_name<T>(proof: Proof, cancel: Arc<AtomicBool>, run: impl FnOnce(Arc<AtomicBool>) -> T) -> T {
    drop(proof.view(&cancel));
    RUNNING.with_borrow_mut(|running| *running = Some((proof, Arc::clone(&cancel))));
    let _running = Running;
    run(cancel)
}

// Asked right before each use of a name: every folder and item the job was proven on is still the one its name leads to.
pub(crate) fn steady() -> Result<(), String> {
    ask(None)
}

// The same for a step that uses one item alone, so what the job did to its other items does not count.
pub(crate) fn steady_item(item: &Path) -> Result<(), String> {
    ask(Some(item))
}

// Whether this is the item this thread's write was admitted for, under at most this many names.
pub(crate) fn admitted(item: &Path, meta: &Metadata, names: u64) -> bool {
    RUNNING.with_borrow(Clone::clone).is_none_or(|(proof, _)| proof.admitted(item, meta, names))
}

// The admitted folder new names go into; None is a write with no job beside it.
pub(crate) fn folder(at: &Path) -> Result<Option<Arc<DestDir>>, String> {
    RUNNING.with_borrow(Clone::clone).map_or(Ok(None), |(proof, _)| proof.folder(at))
}

fn ask(only: Option<&Path>) -> Result<(), String> {
    let running = RUNNING.with_borrow(Clone::clone);
    running.map_or(Ok(()), |(proof, cancel)| proof.steady(only, &cancel))
}

// Closes the job's folders once its last use of them is over, so a drive can be ejected as soon as it answers.
pub(crate) fn release() {
    RUNNING.with_borrow(|running| running.iter().for_each(|(proof, _)| proof.close()));
}

#[cfg(test)]
#[path = "destproved_tests.rs"]
mod tests;
