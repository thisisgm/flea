// Bulk rename: one validated batch, swaps through temp names, one undo entry.
use crate::backend::ops::valid_name;
use crate::backend::opsdispatch::undowork::Scope;
use crate::backend::renamecompat::batch::{first_alone, names_apart, side_by_side, workers_for, RenameBatch};
use crate::backend::undo::{ItemIdentity, Step};
use crate::error::{from_io, FleaError};
use flea::bytename::ExactText as _;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

// Linux filename components hold at most 255 bytes, the same bound the TUI batch enforces.
const NAME_BYTES: usize = 255;
// The staged names swaps ride through, named in the error when one strands them.
pub(crate) const TEMP_PREFIX: &str = ".flea-bulk-";

// The landed steps with the batch counts, factored out so the worker outcome stays readable.
pub(crate) type BulkOutcome = (Vec<Step>, Result<(usize, usize), FleaError>);

// Sample output: {"t":"bulkrenamed","ok":5,"unchanged":1}
pub fn bulkrenamed_line(ok: usize, unchanged: usize) -> String {
    format!(r#"{{"t":"bulkrenamed","ok":{},"unchanged":{}}}"#, ok, unchanged)
}

fn refused(message: &str) -> FleaError {
    FleaError { where_: "bulkrename".to_string(), path: String::new(), msg: message.to_string() }
}

// Names the item that went missing or was replaced, so a long batch says which one.
fn changed(path: &Path) -> FleaError {
    FleaError { path: path.to_string_lossy().into_owned(), ..refused("Bulk rename refused: a selected item changed.") }
}

struct Item {
    source: PathBuf,
    dest: PathBuf,
    before: ItemIdentity,
}

// The whole batch is checked before anything moves, so a refusal touches nothing.
fn plan(paths: &[String], names: &[String]) -> Result<(Vec<Item>, usize), FleaError> {
    if paths.is_empty() || paths.len() != names.len() {
        return Err(refused("Bulk rename needs the same number of names as items."));
    }
    let sources: Vec<PathBuf> = paths.iter().map(flea::bytename::exact).collect();
    let unique: BTreeSet<&PathBuf> = sources.iter().collect();
    if unique.len() != sources.len() || sources.iter().any(|p| !p.is_absolute()) {
        return Err(refused("Bulk rename needs unique absolute paths."));
    }
    let parent = sources[0].parent().ok_or_else(|| refused("Bulk rename works in one folder at a time."))?.to_path_buf();
    for source in &sources {
        if source.parent() != Some(parent.as_path()) {
            return Err(refused("Bulk rename works in one folder at a time."));
        }
    }
    // One identity per source, so a replaced file cannot be renamed as the old one.
    let workers = workers_for(&parent, sources.len());
    let (before, gone) = first_alone(workers, &sources, |source| {
        let meta = source_metadata(source).map_err(|_| changed(source))?;
        Ok(ItemIdentity::record(&meta))
    });
    if let Some(error) = gone {
        return Err(error);
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut items: Vec<Item> = Vec::with_capacity(sources.len());
    let mut unchanged = 0usize;
    for ((source, name), identity) in sources.into_iter().zip(names.iter()).zip(before) {
        if !valid_name(name) || name.contains(['\r', '\n']) || name.len() > NAME_BYTES {
            return Err(refused("Bulk rename refused: a name is invalid."));
        }
        if !seen.insert(name.clone()) {
            return Err(refused("Bulk rename refused: two names collide."));
        }
        let dest = parent.join(name);
        if dest == source {
            unchanged += 1;
            continue;
        }
        items.push(Item { source, dest, before: identity });
    }
    let sources_now: BTreeSet<PathBuf> = paths.iter().map(flea::bytename::exact).collect();
    let (_, taken) = side_by_side(workers, &items, |item| match item.dest.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) if sources_now.contains(&item.dest) => Ok(()),
        Ok(_) => Err(refused("Bulk rename refused: a destination already exists.")),
        Err(e) => Err(from_io("bulkrename", &item.dest.exact_text(), &e)),
    });
    taken.map_or(Ok((items, unchanged)), Err)
}

fn confirm_parent(confirm: &mut crate::backend::durable::Durability, parent: &Path) {
    if confirm.durable
        && let Err(error) = confirm.flush_dirs()
    {
        eprintln!(
            "flea: rename in {} landed but the drive did not confirm the folder: {}",
            parent.display(),
            error
        );
    }
}

// Hold the folder inode open for the batch so it cannot be freed and reused mid-batch;
// comparing (dev, ino, kind) then catches replacement without tripping on overlayfs copy-up birth times.
fn hold_folder(parent: &Path) -> Result<(std::fs::File, ItemIdentity), FleaError> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_PATH | crate::oflags::O_DIRECTORY)
        .open(parent)
        .map_err(|_| changed(parent))?;
    let meta = file.metadata().map_err(|_| changed(parent))?;
    Ok((file, ItemIdentity::record(&meta)))
}

fn folder_identity(parent: &Path) -> Result<ItemIdentity, FleaError> {
    std::fs::metadata(parent)
        .map(|meta| ItemIdentity::record(&meta))
        .map_err(|_| changed(parent))
}

fn same_held_folder(before: &ItemIdentity, after: &ItemIdentity) -> bool {
    before.parts() == after.parts()
}

fn inspect_after(path: &Path) -> Result<ItemIdentity, FleaError> {
    path.symlink_metadata()
        .map(|meta| ItemIdentity::record(&meta))
        .map_err(|e| from_io("bulkrename", &path.exact_text(), &e))
}

fn move_one(batch: &RenameBatch, from: &Path, to: &Path, before: ItemIdentity) -> Result<Step, FleaError> {
    move_one_with(batch, from, to, before, inspect_after)
}

fn move_one_with(batch: &RenameBatch, from: &Path, to: &Path, before: ItemIdentity, inspect: impl Fn(&Path) -> Result<ItemIdentity, FleaError>) -> Result<Step, FleaError> {
    batch.rename(from, to, before.can_link()).map_err(of_bulk)?;
    Ok(landed(from, to, before, inspect))
}

fn of_bulk(error: FleaError) -> FleaError {
    FleaError { where_: "bulkrename".to_string(), ..error }
}

// The rename has landed, so an unreadable identity keeps the step with the one it moved with.
fn landed(from: &Path, to: &Path, before: ItemIdentity, inspect: impl Fn(&Path) -> Result<ItemIdentity, FleaError>) -> Step {
    let after = inspect(to).unwrap_or_else(|_| before.clone());
    Step::Moved { from: from.to_path_buf(), to: to.to_path_buf(), before, after, rename_fat: false }
}

// Swaps and cycles ride through temp names in the same folder, so a to b and b to a works.
fn execute(items: Vec<Item>) -> (Vec<Step>, Result<usize, FleaError>) {
    execute_with(items, || {}, folder_identity)
}

fn execute_with(
    items: Vec<Item>,
    between_phases: impl FnOnce(),
    inspect_folder: impl FnOnce(&Path) -> Result<ItemIdentity, FleaError>,
) -> (Vec<Step>, Result<usize, FleaError>) {
    if items.is_empty() {
        return (Vec::new(), Ok(0));
    }
    let parent = items[0].source.parent().unwrap_or(Path::new("/")).to_path_buf();
    let (held_folder, folder_before) = match hold_folder(&parent) {
        Ok(held) => held,
        Err(error) => return (Vec::new(), Err(error)),
    };
    // Each source is read again before the first move, so one replaced since the plan refuses the whole batch.
    let workers = workers_for(&parent, items.len());
    let (_, replaced) = side_by_side(workers, &items, |item| match source_metadata(&item.source) {
        Ok(meta) if item.before.same_item(&ItemIdentity::record(&meta)) => Ok(()),
        _ => Err(changed(&item.source)),
    });
    if let Some(error) = replaced {
        return (Vec::new(), Err(error));
    }
    let mut confirm = crate::backend::durable::Durability::begin(&parent);
    if confirm.durable {
        confirm.touch(&parent);
    }
    let sources: BTreeSet<PathBuf> = items.iter().map(|item| item.source.clone()).collect();
    let dests: BTreeSet<PathBuf> = items.iter().map(|item| item.dest.clone()).collect();
    // A source another item lands on is the occupant, so it is the one that moves aside.
    let staged: BTreeSet<PathBuf> = sources.intersection(&dests).cloned().collect();
    let batch = RenameBatch::default();
    let mut steps: Vec<Step> = Vec::new();
    let mut live: BTreeMap<PathBuf, (PathBuf, ItemIdentity)> = BTreeMap::new();
    // Occupants move aside first, each temp exclusive so it cannot take an existing name.
    for item in &items {
        if !staged.contains(&item.source) {
            live.insert(item.source.clone(), (item.source.clone(), item.before.clone()));
            continue;
        }
        let mut counter = 0u32;
        let temp = loop {
            counter += 1;
            let candidate = parent
                .join(format!("{TEMP_PREFIX}{}-{}-{}", std::process::id(), steps.len(), counter));
            if sources.contains(&candidate) || dests.contains(&candidate) {
                continue;
            }
            match candidate.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break candidate,
                _ => continue,
            }
        };
        match move_one(&batch, &item.source, &temp, item.before.clone()) {
            Ok(step) => {
                let after = match &step {
                    Step::Moved { after, .. } => after.clone(),
                    _ => item.before.clone(),
                };
                steps.push(step);
                live.insert(item.source.clone(), (temp, after));
            }
            Err(error) => {
                if !steps.is_empty() {
                    confirm_parent(&mut confirm, &parent);
                }
                return (steps, Err(error));
            }
        }
    }
    let staged_steps = steps.len();
    if staged_steps > 0 {
        confirm_parent(&mut confirm, &parent);
    }
    between_phases();
    let same = inspect_folder(&parent)
        .is_ok_and(|now| same_held_folder(&folder_before, &now));
    if !same {
        return (steps, Err(stranded_error(changed(&parent), &live)));
    }
    // Names that no server takes for one another need no order, so a server can take them together; what landed before an error stays for Undo.
    if workers > 1 && staged.is_empty() && names_apart(&sources, &dests, items.len()) && distinct_sources(&items) {
        let (moved, error) = batch.rename_together(
            workers,
            &items,
            |item| (&item.source, &item.dest, item.before.can_link()),
            |item| landed(&item.source, &item.dest, item.before.clone(), inspect_after),
        );
        if !moved.is_empty() {
            confirm_parent(&mut confirm, &parent);
        }
        let ok = moved.len();
        return (moved, error.map_or(Ok(ok), |error| Err(of_bulk(error))));
    }
    for item in &items {
        let (from, before) = live.get(&item.source).cloned().unwrap_or((item.source.clone(), item.before.clone()));
        match move_one(&batch, &from, &item.dest, before.clone()) {
            Ok(step) => {
                live.insert(item.source.clone(), (item.dest.clone(), before));
                steps.push(step);
            }
            Err(error) => {
                if steps.len() > staged_steps {
                    confirm_parent(&mut confirm, &parent);
                }
                return (steps, Err(stranded_error(error, &live)));
            }
        }
    }
    if steps.len() > staged_steps {
        confirm_parent(&mut confirm, &parent);
    }
    drop(held_folder);
    let ok = steps.len();
    (steps, Ok(ok))
}

fn distinct_sources(items: &[Item]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().all(|item| {
        let (dev, ino, _) = item.before.parts();
        seen.insert((dev, ino))
    })
}

fn source_metadata(path: &Path) -> std::io::Result<std::fs::Metadata> {
    #[cfg(test)]
    let path = crate::backend::renamecompat::batch::fake::source(path);
    path.symlink_metadata()
}

// A failed second loop strands what is still staged, so the error names the temp leaves and the undo that restores them.
fn stranded_error(mut error: FleaError, live: &BTreeMap<PathBuf, (PathBuf, ItemIdentity)>) -> FleaError {
    let mut temps: Vec<String> = live.values()
        .filter_map(|(at, _)| at.file_name().map(|n| n.to_string_lossy().to_string()))
        .filter(|name| name.starts_with(TEMP_PREFIX)).collect();
    temps.sort();
    if temps.is_empty() {
        return error;
    }
    error.msg = format!("{} Staged copies remain under {}. Undo restores them.", error.msg, temps.join(", "));
    error
}

// A local batch answers inline; a remote batch runs on its own worker and answers slow after its deadline.
pub(crate) fn do_bulkrename(out: &mut impl Write, ops: &mut super::opsdispatch::Ops, paths: Vec<String>, names: Vec<String>) -> Vec<PathBuf> {
    let sources: Vec<PathBuf> = paths.iter().map(flea::bytename::exact).collect();
    let folder = paths
        .first()
        .and_then(|first| flea::bytename::view(first).parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("/"));
    do_bulkrename_with(out, ops, sources, folder, super::iomount::CALL_DEADLINE, move || {
        Ok(bulk_work(paths, names))
    })
}

pub(crate) fn do_bulkrename_with<F>(
    out: &mut impl Write,
    ops: &mut super::opsdispatch::Ops,
    sources: Vec<PathBuf>,
    folder: PathBuf,
    deadline: std::time::Duration,
    work: F,
) -> Vec<PathBuf>
where
    F: FnOnce() -> Result<BulkOutcome, FleaError> + Send + 'static,
{
    if ops.live.running().is_some() {
        let e = super::opsreq::op_err("bulkrename", "", "an operation is already running");
        writeln!(out, "{}", super::proto::error_line(&e)).ok();
        out.flush().ok();
        return Vec::new();
    }
    // A source or the folder on a pending mount waits, so the late journal lands first.
    if super::opsdispatch::pending_busy_for(
        out,
        ops,
        "bulkrename",
        &sources,
        std::slice::from_ref(&folder),
    ) {
        return Vec::new();
    }
    let remote = super::iomount::first_remote(&sources)
        .map(|(_, mount)| mount)
        .or_else(|| super::iomount::remote_mount(&folder));
    if let Some(mount) = remote {
        let failed = super::iomount::internal_failure("bulkrename", &folder);
        let write = super::renamework::RemoteWrite {
            op: "bulkrename",
            path: folder.exact_text().into_owned(),
            touches: Some(Scope::into_folder(&mount, &folder)),
            mount,
            sentence: super::iomount::SLOW_BULK_RENAME,
            deadline,
        };
        let failed = move || Ok((Vec::new(), Err(failed)));
        super::renamework::spawn_remote_write(ops, write, work, failed, |id, result| {
            super::opsreq::OpMsg::BulkRenameDone { id, result }
        });
        return Vec::new();
    }
    land_bulkrename(out, ops, 0, work())
}

#[cfg(test)]
pub(crate) fn bulk_work_for_test(paths: Vec<String>, names: Vec<String>) -> BulkOutcome {
    bulk_work(paths, names)
}
// The whole batch is planned and run as one worker job, so a remote plan never holds the loop.
fn bulk_work(paths: Vec<String>, names: Vec<String>) -> BulkOutcome {
    let (items, unchanged) = match plan(&paths, &names) {
        Ok(planned) => planned,
        Err(error) => return (Vec::new(), Err(error)),
    };
    if items.is_empty() {
        return (Vec::new(), Ok((0, unchanged)));
    }
    let want = items.len();
    let (steps, result) = execute(items);
    match result {
        Ok(_) => (steps, Ok((want, unchanged))),
        Err(error) => (steps, Err(error)),
    }
}

// One journal entry per request, so one undo reverses the in-time answer and the late one alike; answers the landed paths for a session patch.
pub(crate) fn land_bulkrename(out: &mut impl Write, ops: &mut super::opsdispatch::Ops, claim: usize, outcome: Result<BulkOutcome, FleaError>) -> Vec<PathBuf> {
    let (steps, result) = outcome.unwrap_or_else(|error| (Vec::new(), Err(error)));
    let touched = super::undo::Journal::touched_paths(&steps);
    // What landed stays journalled as one entry, so z reverts a partial batch too.
    ops.record(claim, "bulkrename", steps);
    match result {
        Ok((ok, unchanged)) => writeln!(out, "{}", bulkrenamed_line(ok, unchanged)).ok(),
        Err(error) => writeln!(out, "{}", super::proto::error_line(&error)).ok(),
    };
    out.flush().ok();
    touched
}

#[cfg(test)]
#[path = "bulkrename_tests.rs"]
mod tests;
