// gio trash is the freedesktop trash this box already shares with every GTK app; nothing about the spec is written here, only an argv and a result.
use super::undo::ItemIdentity;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};

// gio trash --list prints one entry per line as "<uri>\t<original path>".
const LIST_SEP: char = '\t';
// A hung mount must not hold the single operation slot; trashbrowse.rs bounds gio the same way.
pub(crate) const TRASH_TIMEOUT: &str = "10s";
pub(crate) const TRASH_KILL_AFTER: &str = "1s";

// The bound every gio call runs under, shared with trashbrowse so the two never drift.
pub(crate) fn gio_prefix() -> [String; 4] {
    [
        "timeout".to_string(),
        format!("--kill-after={TRASH_KILL_AFTER}"),
        TRASH_TIMEOUT.to_string(),
        "gio".to_string(),
    ]
}

// What a successful trash recorded, which is the only thing that can reverse it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub original: PathBuf,
    pub uri: String,
    // URIs the settle list already held, so a step trashed while the settle list was unreadable resolves at undo.
    pub before: Vec<String>,
    // When the chunk holding a step the settle lists never attributed began, in .trashinfo DeletionDate form, else empty.
    pub trashed_at: String,
    // Set only on an item a failed link or redo could not put back: the folder it came from. Undo returns it there and nowhere
    // else, and no redo follows. Boxed, since a list holds one entry for each item in the Trash.
    pub folder: Option<Box<ItemIdentity>>,
}

impl Entry {
    // A settle the list never answered keeps the path and the time, so undo resolves it then.
    pub fn unresolved(original: PathBuf, before: Vec<String>, trashed_at: String) -> Entry {
        Entry {
            original,
            uri: String::new(),
            before,
            trashed_at,
            folder: None,
        }
    }
}

// A test stands in for gio on its own thread, because a build container has no trash:// to list or restore.
#[cfg(test)]
type StandInFn = std::rc::Rc<dyn Fn(&[&str]) -> Option<std::process::Output>>;
#[cfg(test)]
thread_local! {
    pub(crate) static STAND_IN: std::cell::RefCell<Option<StandInFn>> =
        const { std::cell::RefCell::new(None) };
}

// corner: gio on an unresponsive network mount can hang, which stalls this operation's own thread and nothing else.
pub(crate) fn gio(args: &[&str]) -> Option<std::process::Output> {
    #[cfg(test)]
    if let Some(stand_in) = STAND_IN.with(|slot| slot.borrow().clone()) {
        return stand_in(args);
    }
    let argv = gio_argv(args);
    // Writes forward gio's diagnostic to the user; only listing and metadata output are parsed.
    let mut command = if args.first() == Some(&"info") || args == ["trash", "--list"] {
        crate::backend::locale::command(&argv[0])
    } else {
        std::process::Command::new(&argv[0])
    };
    command.args(flea::bytename::args(&argv[1..])).output().ok()
}

// The argv gio runs under, so the suite pins the bound without spawning a subprocess.
fn gio_argv(args: &[&str]) -> Vec<String> {
    let mut out = gio_prefix().to_vec();
    out.extend(args.iter().map(|s| s.to_string()));
    out
}

// One chunk's worth of paths per gio call, so the 10 s bound measures a stall and not the batch size.
const TRASH_CHUNK: usize = 64;

// The batch's own reason, so a hung mount or a denial reads as what happened rather than silence; `moved` is whether any item already went, in an earlier chunk or by rename.
pub(crate) fn failure_reason(output: &Option<std::process::Output>, moved: bool) -> String {
    match output {
        None if moved => "the Trash could not be reached, so the rest were not moved".to_string(),
        None => "the Trash could not be reached, so nothing was moved".to_string(),
        // timeout kills its own group on the kill-after, so a gio that outlived the first signal ends the wait as signal 9, with no exit code.
        Some(o) if matches!(o.status.code(), Some(124 | 137)) || o.status.signal() == Some(9) => {
            "The Trash took too long to answer".to_string()
        }
        Some(o) => {
            let line = String::from_utf8_lossy(&o.stderr)
                .lines()
                .last()
                .unwrap_or("")
                .trim()
                .to_string();
            if !line.is_empty() {
                line
            } else if moved {
                "the rest could not be moved to the Trash".to_string()
            } else {
                "the items could not be moved to the Trash".to_string()
            }
        }
    }
}

// Sample line: trash:///a.txt\t/home/gm/a.txt
fn parse_list(stdout: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.splitn(2, LIST_SEP);
        let uri = match parts.next() {
            Some(u) if !u.is_empty() => u,
            _ => continue,
        };
        if let Some(original) = parts.next()
            && !original.is_empty()
        {
            out.push(Entry {
                original: PathBuf::from(original),
                uri: uri.to_string(),
                before: Vec::new(),
                trashed_at: String::new(),
                folder: None,
            });
        }
    }
    out
}

// A test counts the expensive call per item, never wall time: every list() here is one gio spawn.
#[cfg(test)]
thread_local! {
    static LIST_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[cfg(test)]
pub(crate) fn test_list_calls() -> usize {
    LIST_CALLS.with(|v| v.get())
}
#[cfg(test)]
pub(crate) fn test_reset_list_calls() {
    LIST_CALLS.with(|v| v.set(0));
}

pub fn list() -> Option<Vec<Entry>> {
    #[cfg(test)]
    LIST_CALLS.with(|v| v.set(v.get() + 1));
    // None unless gio exited 0, so a list cut short by the wait journals no URI at all.
    match gio(&["trash", "--list"]) {
        Some(o) if o.status.success() => Some(parse_list(&String::from_utf8_lossy(&o.stdout))),
        _ => None,
    }
}

// The URI is captured here, not looked up later, because two files trashed from one path both list that same original.
pub fn trash(paths: &[PathBuf]) -> (Vec<Entry>, usize, String) {
    match trash_checked(paths, None) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("flea: {}", error);
            (Vec::new(), paths.len(), error)
        }
    }
}

pub(crate) fn trash_checked(
    paths: &[PathBuf],
    selection: Option<&[super::menu_actions::Selected]>,
) -> Result<(Vec<Entry>, usize, String), String> {
    trash_announcing(paths, selection, &mut |_, _, _| {})
}

// announce(moved, failed, reason) fires once gio has returned and the disk shows the outcome, before the settle list that only names the journal's URIs.
pub(crate) fn trash_announcing(
    paths: &[PathBuf],
    selection: Option<&[super::menu_actions::Selected]>,
    announce: &mut dyn FnMut(&[PathBuf], usize, &str),
) -> Result<(Vec<Entry>, usize, String), String> {
    trash_announcing_with_late(paths, selection, announce, None)
}

pub(crate) fn trash_announcing_with_late(
    paths: &[PathBuf],
    selection: Option<&[super::menu_actions::Selected]>,
    announce: &mut dyn FnMut(&[PathBuf], usize, &str),
    on_late: Option<super::topdirtrash::LatePublish>,
) -> Result<(Vec<Entry>, usize, String), String> {
    let (quiet_gone, paths) = match paths.first() {
        Some(path) if path.as_os_str().is_empty() => (true, &paths[1..]),
        _ => (false, paths),
    };
    validate_sources(selection, paths)?;
    if paths.is_empty() {
        return Ok((Vec::new(), 0, String::new()));
    }
    let mut topdir = super::topdirtrash::Batch::read();
    let table = super::iomount::mount_table()
        .unwrap_or_else(|_| super::mountinfo::MountTable::empty());
    let mut mounts = super::mountinfo::ByParent::new(table);
    let remote: Vec<Option<PathBuf>> = paths.iter().map(|p| topdir.remote_trash_mount(p)).collect();
    // An item on the home Trash's own mount renames into it, so that mount never gets a second Trash.
    let home = if remote.iter().any(Option::is_some) { super::hometrash::home_trash_root() } else { None };
    let home = home.map(|root| mounts.classify(&root).0);
    let (sshfs_idx, other_idx): (Vec<usize>, Vec<usize>) = (0..paths.len())
        .partition(|&i| remote[i].is_some() && remote[i] != home);
    if sshfs_idx.is_empty() {
        return trash_other(paths, quiet_gone, selection, &mut topdir, &mut mounts, announce);
    }
    trash_with_sshfs(paths, quiet_gone, selection, &mut topdir, &mut mounts, &sshfs_idx, &other_idx, announce, on_late)
}

fn validate_sources(selection: Option<&[super::menu_actions::Selected]>, paths: &[PathBuf]) -> Result<(), String> {
    super::opsreq::destdir::proved::steady()?;
    if selection.is_none() { return Ok(()); }
    let table = super::iomount::mount_table().unwrap_or_else(|_| super::mountinfo::MountTable::empty());
    let mut reads = super::opsreq::SourceReads::new(table);
    super::menu_actions::validate_with(selection, paths, |item| {
        reads.metadata(&item.path, Some(item), "trash", None).map(drop)
    })
}

fn can_direct_trash(
    topdir: &mut super::topdirtrash::Batch,
    path: &Path,
    (mount, remote): (&Path, bool),
    home: (bool, Option<&Path>),
) -> bool {
    let skip_home = remote && (!home.0 || home.1 != Some(mount));
    (!skip_home && super::hometrash::renames_to_home(path))
        || (!remote && super::topdirtrash::renames_to_topdir(topdir, path))
}

fn trash_other(
    paths: &[PathBuf],
    quiet_gone: bool,
    selection: Option<&[super::menu_actions::Selected]>,
    topdir: &mut super::topdirtrash::Batch,
    mounts: &mut super::mountinfo::ByParent,
    announce: &mut dyn FnMut(&[PathBuf], usize, &str),
) -> Result<(Vec<Entry>, usize, String), String> {
    let classes: Vec<(PathBuf, bool)> = paths.iter().map(|p| mounts.classify_nofollow(p)).collect();
    let any_remote = classes.iter().any(|(_, remote)| *remote);
    let looks = gio_batch::look_all(paths, any_remote);
    if any_remote && looks.iter().all(|s| *s == gio_batch::Look::Unknown) {
        let reason = "The Trash took too long to answer".to_string();
        announce(&[], paths.len(), &reason);
        return Ok((Vec::new(), paths.len(), reason));
    }
    // Issue 88, nixfred: a path already gone before the call must fail rather than journal an empty step.
    let (mut present, mut present_class) = (Vec::new(), Vec::new());
    let (mut missing, mut unknown) = (0usize, 0usize);
    for ((p, look), class) in paths.iter().zip(looks).zip(classes) {
        match look {
            gio_batch::Look::Present(id) => {
                // Plain items keep the parent classification; symlinks follow the leaf as before.
                let class = if id.parts().2 == 0o120000 { mounts.classify(p) } else { class };
                present.push(p);
                present_class.push(class);
            }
            gio_batch::Look::Gone => missing += 1,
            gio_batch::Look::Unknown => unknown += 1,
        }
    }
    if present.is_empty() {
        let failed = if quiet_gone { unknown } else { missing + unknown };
        let reason = if unknown > 0 {
            "The Trash took too long to answer".to_string()
        } else if quiet_gone || missing == 0 {
            String::new()
        } else {
            "those items are already gone".to_string()
        };
        return Ok((Vec::new(), failed, reason));
    }
    let home = super::hometrash::home_trash_root().map(|r| mounts.classify(&r));
    let home_ref = (home.as_ref().is_some_and(|(_, r)| *r), home.as_ref().map(|(m, _)| m.as_path()));
    let (direct, mut rest): (Vec<usize>, Vec<usize>) = (0..present.len()).partition(|&i| {
        can_direct_trash(topdir, present[i], (&present_class[i].0, present_class[i].1), home_ref)
    });
    let mut before = if rest.is_empty() { None } else { Some(list()) };
    validate_sources(selection, paths)?;
    let mut entries: Vec<Option<Entry>> = vec![None; present.len()];
    let mut failed = if quiet_gone { unknown } else { missing + unknown };
    let (mut unsynced, mut durable) = (std::collections::BTreeSet::new(), None);
    for i in direct {
        let moved = super::hometrash::rename_to_home(present[i], &mut unsynced, &mut durable)
            .or_else(|| super::topdirtrash::rename_to_topdir(topdir, present[i], &mut unsynced));
        match moved {
            Some(Ok(entry)) => entries[i] = Some(entry),
            Some(Err(_)) => failed += 1,
            None => rest.push(i),
        }
    }
    let stop_reason = (unknown > 0).then(|| "The Trash took too long to answer".to_string());
    gio_batch::finish(&present, entries, rest, failed, stop_reason, before.take(), &mut unsynced, announce)
}

#[allow(clippy::too_many_arguments)]
fn trash_with_sshfs(
    paths: &[PathBuf],
    quiet_gone: bool,
    selection: Option<&[super::menu_actions::Selected]>,
    topdir: &mut super::topdirtrash::Batch,
    mounts: &mut super::mountinfo::ByParent,
    sshfs_idx: &[usize],
    other_idx: &[usize],
    announce: &mut dyn FnMut(&[PathBuf], usize, &str),
    on_late: Option<super::topdirtrash::LatePublish>,
) -> Result<(Vec<Entry>, usize, String), String> {
    let home = super::hometrash::home_trash_root().map(|r| mounts.classify(&r));
    let home_ref = (home.as_ref().is_some_and(|(_, r)| *r), home.as_ref().map(|(m, _)| m.as_path()));
    let present: Vec<&PathBuf> = paths.iter().collect();
    let mut entries: Vec<Option<Entry>> = vec![None; paths.len()];
    let mut failed = 0usize;
    let mut rest: Vec<usize> = Vec::new();
    let (mut unsynced, mut durable) = (std::collections::BTreeSet::new(), None);
    let mut other_direct = Vec::new();
    for &i in other_idx {
        let (mut mount, mut remote) = mounts.classify_nofollow(&paths[i]);
        match &gio_batch::look_all(std::slice::from_ref(&paths[i]), remote)[0] {
            gio_batch::Look::Gone => { if !quiet_gone { failed += 1; } continue; }
            gio_batch::Look::Unknown => { failed += 1; continue; }
            gio_batch::Look::Present(id) => {
                if id.parts().2 == 0o120000 { (mount, remote) = mounts.classify(&paths[i]); }
            }
        }
        if can_direct_trash(topdir, &paths[i], (&mount, remote), home_ref) {
            other_direct.push(i);
        } else {
            rest.push(i);
        }
    }
    let mut before = if rest.is_empty() { None } else { Some(list()) };
    validate_sources(selection, paths)?;
    for i in other_direct {
        let moved = super::hometrash::rename_to_home(&paths[i], &mut unsynced, &mut durable)
            .or_else(|| super::topdirtrash::rename_to_topdir(topdir, &paths[i], &mut unsynced));
        match moved {
            Some(Ok(entry)) => entries[i] = Some(entry),
            Some(Err(_)) => failed += 1,
            None => rest.push(i),
        }
    }
    let sshfs = super::topdirtrash::trash_sshfs_with_late(topdir, paths, sshfs_idx, on_late);
    for (i, entry) in sshfs.entries { entries[i] = Some(entry); }
    if !quiet_gone { failed += sshfs.missing; }
    failed += sshfs.stopped_failed;
    let mut stop_reason = sshfs.stop_reason;
    if !sshfs.fallback.is_empty() {
        let fb_paths: Vec<PathBuf> = sshfs.fallback.iter().map(|&i| paths[i].clone()).collect();
        for (&i, state) in sshfs.fallback.iter().zip(gio_batch::probe_states(&fb_paths, true)) {
            match state {
                gio_batch::PathState::Present => rest.push(i),
                gio_batch::PathState::Gone if !quiet_gone => failed += 1,
                gio_batch::PathState::Gone => {}
                gio_batch::PathState::Unknown => {
                    failed += 1;
                    stop_reason.get_or_insert_with(|| "The Trash took too long to answer".to_string());
                }
            }
        }
    }
    gio_batch::finish(&present, entries, rest, failed, stop_reason, before.take(), &mut unsynced, announce)
}

// The one sentence a batch's failures share, so the early announce and the final result never word it differently.
fn trash_reason(
    failed: usize,
    gio_failed: bool,
    still_here: usize,
    output: &Option<std::process::Output>,
    moved: bool,
) -> String {
    if failed == 0 {
        String::new()
    } else if gio_failed {
        failure_reason(output, moved)
    } else if still_here > 0 {
        "those items are still there".to_string()
    } else {
        "those items are already gone".to_string()
    }
}

#[path = "trash_gio.rs"]
pub(crate) mod gio_batch;
#[path = "trashentries.rs"]
mod entries;
#[cfg(test)]
pub(crate) use entries::newest_entry_for;
pub(crate) use entries::{uris_at, NewEntries};
#[path = "trashrestore.rs"]
mod restoring;
pub use restoring::restore;
pub(crate) use restoring::err as restore_error;
#[cfg(test)]
use restoring::{stamp_secs, CHUNK_SECS, SECS_PER_DAY};
#[path = "trashstep.rs"]
mod step;
pub(crate) use step::{decode_step, encode_step};

#[cfg(test)]
#[path = "trashfast_tests.rs"]
mod fast;
#[cfg(test)]
#[path = "trash_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "trashundo_tests.rs"]
mod undo_tests;
#[cfg(test)]
#[path = "trashwording_tests.rs"]
mod wording;

#[cfg(test)]
#[path = "trash_remote_tests.rs"]
mod remote_tests;

#[cfg(test)]
#[path = "trash_links_tests.rs"]
mod links_tests;
