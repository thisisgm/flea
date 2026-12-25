// The folder a transfer, a link or a pasted image was shown, held open so no swap of its name moves a write elsewhere.
use super::{op_err, OpMsg};
use crate::backend::collide::TRASH_REFUSED;
use crate::backend::copyfile::{held_path, open_dir};
use crate::backend::menu_actions::Selected;
use crate::backend::undo::{privatedir::hold_folder, ItemIdentity, Step};
use crate::backend::{homerestore, hometrash, topdirtrash, trash};
use crate::error::{from_io, FleaError};
use crate::jsondoc::Json;
use flea::bytename::ExactText as _;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard};

pub const DEST_REPLACED: &str = "the destination folder changed, so nothing was written there";
pub(crate) const NOT_RETURNED: &str = "the Trash could not return it to the held folder";
pub(crate) const DEST_MALFORMED: &str =
    "the destination folder's identity was not readable, so nothing was written there";
pub(crate) const DEST_OUT_OF_SCOPE: &str =
    "a shelf or menu transfer takes no destination identity, so nothing was written there";

const SOURCE_MALFORMED: &str =
    "the shelf or menu this transfer names was not readable, so nothing was written there";

const FD_ROOT: &[u8] = b"/proc/self/fd/";

// The dev and ino a request names for its destination: none, a whole pair, or why the request is refused.
pub(crate) type Asked = Result<Option<(u64, u64)>, &'static str>;

// Sample input: 56 gives 56; -1, 5.5, 5e3, "5" and null give None.
fn whole(value: &Json) -> Option<u64> {
    match value {
        Json::Num(text) => text.parse().ok(),
        _ => None,
    }
}

// Sample input: {"c":"transfer","dest":"/d/A","destDev":56,"destIno":12}, the folder open in place that a paste names; both or neither, each one whole number.
// The caller parses the whole line, so spacing or an escape in a key never reads as a request without the pair.
pub(crate) fn held_dest(request: &Json) -> Asked {
    let id = |key| request.get(key).map(whole);
    match (id("destDev"), id("destIno")) {
        (None, None) if request.as_object().is_some() => Ok(None),
        (Some(Some(dev)), Some(Some(ino))) => Ok(Some((dev, ino))),
        _ => Err(DEST_MALFORMED),
    }
}

// Sample input: {"c":"transfer","shelf":"9f2c"} or {"c":"transfer","menuId":4}; either names sources with checks of their own, so neither takes a pair.
// Only a missing key means neither: a null names something that could not be read.
pub(crate) fn transfer_source(request: &Json) -> (String, usize, Asked) {
    let shelf = match request.get("shelf") {
        None => Some(String::new()),
        Some(token) => token.as_str().map(str::to_string),
    };
    let menu_id = match request.get("menuId") {
        None => Some(0),
        Some(id) => whole(id).and_then(|id| usize::try_from(id).ok()),
    };
    let (Some(shelf), Some(menu_id)) = (shelf, menu_id) else {
        return (String::new(), 0, Err(SOURCE_MALFORMED));
    };
    let asked = match held_dest(request) {
        Ok(Some(_)) if !shelf.is_empty() || menu_id != 0 => Err(DEST_OUT_OF_SCOPE),
        asked => asked,
    };
    (shelf, menu_id, asked)
}

// The pair a request may start with, or None once its refusal is answered.
pub(crate) fn asked_dest(
    out: &mut impl Write,
    command: &str,
    dest: &str,
    asked: Asked,
) -> Option<Option<(u64, u64)>> {
    asked
        .map_err(|why| {
            let refusal = crate::backend::proto::error_line(&op_err(command, dest, why));
            let _ = writeln!(out, "{refusal}");
            let _ = out.flush();
        })
        .ok()
}

// held is the directory the asker was shown, so another folder or a link that took its name is refused.
pub(crate) fn checked_dest(
    dest: &str,
    require_writable: bool,
    held: Option<(u64, u64)>,
) -> Result<PathBuf, FleaError> {
    let p = flea::bytename::exact(dest);
    if !p.is_absolute() {
        return Err(op_err(
            "transfer",
            dest,
            "a destination must be an absolute path",
        ));
    }
    let body = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let owned = p.clone();
    let dest_owned = dest.to_string();
    let held = held.map(|held| Selected::opened(dest, held));
    crate::backend::iomount::call(&p, &body, "transfer", move || {
        let refuse = |msg| Err(op_err("transfer", &dest_owned, msg));
        match owned.metadata() {
            _ if held.is_some_and(|held| held.current().is_err()) => refuse(DEST_REPLACED),
            Ok(m) if !m.is_dir() => refuse("the destination is not a folder"),
            Ok(_) if require_writable && !crate::backend::ops::dir_writable(&owned) => {
                refuse("that folder cannot be written")
            }
            Ok(_) => Ok(owned),
            Err(e) => Err(from_io("transfer", &dest_owned, &e)),
        }
    })
    .unwrap_or_else(Err)
}

// Every folder held open now, by descriptor, with the name it was shown under.
static HELD: Mutex<Vec<(RawFd, PathBuf)>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<(RawFd, PathBuf)>> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// Sample input: "/proc/self/fd/9/a/b" while 9 holds the folder shown as "/d/A" gives that folder and "a/b".
fn split(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let rest = path.as_os_str().as_bytes().strip_prefix(FD_ROOT)?;
    let mut parts = Path::new(std::ffi::OsStr::from_bytes(rest)).components();
    let fd: RawFd = parts.next()?.as_os_str().to_str()?.parse().ok()?;
    let shown = held().iter().find(|(held, _)| *held == fd)?.1.clone();
    Some((shown, parts.as_path().to_path_buf()))
}

// Whether a path reaches its item through a held folder, which no child process and no later reader can follow.
pub(crate) fn is_held(path: &Path) -> bool {
    split(path).is_some()
}

// The name a held path was shown under, for a rule that reads mounts or records by name; any other path is itself.
pub(crate) fn spelled(path: &Path) -> Cow<'_, Path> {
    match split(path) {
        Some((shown, rest)) if rest.as_os_str().is_empty() => Cow::Owned(shown),
        Some((shown, rest)) => Cow::Owned(shown.join(rest)),
        None => Cow::Borrowed(path),
    }
}

// One operation's destination: the directory itself, by descriptor, and the name its asker was shown.
pub(crate) struct DestDir {
    dir: std::fs::File,
    at: PathBuf,
    shown: Selected,
}

impl DestDir {
    // The name is opened once without following a link, and what opened must be the directory that was shown.
    pub(crate) fn open(shown: Selected) -> Result<DestDir, &'static str> {
        let dir = open_dir(&shown.path).map_err(|_| shown.gone)?;
        if !dir.metadata().is_ok_and(|meta| shown.is(&meta)) {
            return Err(shown.gone);
        }
        Ok(DestDir::hold(dir, shown))
    }

    // The folder a journaled step was made in. Its recorded name may be a link to it, so this follows one; the caller
    // compares the name with its record, and `leads` compares the folder with the name.
    pub(crate) fn recorded(path: &Path) -> std::io::Result<DestDir> {
        let dir = hold_folder(path)?;
        let folder = ItemIdentity::record(&dir.metadata()?);
        Ok(DestDir::taken(dir, &folder, path))
    }

    // A folder already held open, under the name a step recorded for it.
    pub(crate) fn taken(dir: std::fs::File, folder: &ItemIdentity, path: &Path) -> DestDir {
        let (dev, ino, _) = folder.parts();
        DestDir::hold(dir, Selected::opened(&path.exact_text(), (dev, ino)))
    }

    fn hold(dir: std::fs::File, shown: Selected) -> DestDir {
        let at = held_path(&dir);
        held().push((dir.as_raw_fd(), shown.path.clone()));
        DestDir { dir, at, shown }
    }

    // The shown name, through a link if it is one, still leads to this directory.
    pub(crate) fn leads(&self) -> bool {
        self.shown
            .path
            .metadata()
            .is_ok_and(|meta| self.shown.is(&meta))
    }

    // Which folder the descriptor holds, whatever any name leads to.
    pub(crate) fn identity(&self) -> std::io::Result<ItemIdentity> {
        Ok(ItemIdentity::record(&self.dir.metadata()?))
    }

    // Every write goes below this path, which names the held directory whatever its own name means by then.
    pub(crate) fn at(&self) -> &Path {
        &self.at
    }

    // The shown name still means this directory, so an item not started yet may still land in it.
    pub(crate) fn stands(&self) -> Result<(), &'static str> {
        self.shown.current().map_err(|_| self.shown.gone)?;
        #[cfg(test)]
        test_hook::passed(&self.shown.path);
        Ok(())
    }

    // A sentence that names an item below the held path names it as the asker knows it.
    pub(crate) fn say(&self, text: String) -> String {
        let at = self.at.to_string_lossy();
        if !text.contains(&*at) {
            return text;
        }
        let shown = self.shown.path.display().to_string();
        let mut parts = text.split(&*at);
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            // Descriptor 7's path is also the start of descriptor 71's.
            let whole = !part.starts_with(|c: char| c.is_ascii_digit());
            out.push_str(if whole { &shown } else { &at });
            out.push_str(part);
        }
        out
    }

    // The journal outlives the descriptor, so its steps carry the shown name.
    pub(crate) fn respell(&self, steps: &mut [Step]) {
        for step in steps {
            match step {
                Step::Moved { from, to, .. } => {
                    respell(from);
                    respell(to);
                }
                Step::Copied { to, manifest, .. } => {
                    respell(to);
                    if let Some(manifest) = manifest {
                        manifest.respell(respell);
                    }
                }
                Step::Created { path }
                | Step::Linked { path, .. }
                | Step::MadeDir { path, .. }
                | Step::MadeFile { path, .. }
                | Step::RemovedEmptyDir { path, .. } => respell(path),
                Step::Trashed(entry) => respell(&mut entry.original),
                Step::Mode { .. } | Step::Tags { .. } | Step::Barrier => {}
            }
        }
    }

    // Runs a transfer on the held path and passes its answers on under the shown name, in the order they were sent.
    pub(crate) fn relay(self, tx: &Sender<OpMsg>, run: impl FnOnce(&DestDir, Sender<OpMsg>)) {
        let (inner, answers) = channel();
        let folder = &self;
        let done = std::thread::scope(|scope| {
            let relay = scope.spawn(move || {
                let mut done = None;
                for answer in answers {
                    let answer = folder.answer(answer);
                    if matches!(answer, OpMsg::TransferDone { .. } | OpMsg::MergeDone { .. }) {
                        done = Some(answer);
                    } else {
                        let _ = tx.send(answer);
                    }
                }
                done
            });
            run(folder, inner);
            relay.join().ok().flatten()
        });
        // The done line lets the drive be ejected, so the folder closes before it goes out.
        drop(self);
        if let Some(done) = done {
            let _ = tx.send(done);
        }
    }

    fn answer(&self, mut answer: OpMsg) -> OpMsg {
        match &mut answer {
            OpMsg::Item { err, .. } => *err = self.say(std::mem::take(err)),
            OpMsg::TransferDone {
                entry,
                note,
                refused,
                ..
            }
            | OpMsg::MergeDone {
                entry,
                note,
                refused,
                ..
            } => {
                self.respell(&mut entry.steps);
                *note = self.say(std::mem::take(note));
                for (name, why) in refused {
                    *name = self.say(std::mem::take(name));
                    *why = self.say(std::mem::take(why));
                }
            }
            _ => {}
        }
        answer
    }
}

impl Drop for DestDir {
    // The number is forgotten before the descriptor closes, so a later file that takes it is never read as this folder.
    fn drop(&mut self) {
        let fd = self.dir.as_raw_fd();
        held().retain(|(held, _)| *held != fd);
    }
}

fn respell(path: &mut PathBuf) {
    if let Cow::Owned(shown) = spelled(path) {
        *path = shown;
    }
}

// gio resolves a name in its own process, so an item below a held folder reaches the Trash through this one alone.
pub(crate) fn trash_held(
    item: &Path,
    cancel: &AtomicBool,
    unsynced: &mut BTreeSet<PathBuf>,
    durable: &mut Option<bool>,
    mounts: &mut Option<topdirtrash::Batch>,
) -> Result<trash::Entry, String> {
    if item.symlink_metadata().is_err() {
        return Err(TRASH_REFUSED.to_string());
    }
    hometrash::rename_to_home(item, unsynced, durable)
        .or_else(|| {
            let mounts = mounts.get_or_insert_with(topdirtrash::Batch::read);
            topdirtrash::rename_to_replace_topdir(mounts, item, unsynced)
        })
        .unwrap_or_else(|| hometrash::trash_to_home(item, cancel))
}

// A link's one replaced item, whose folders sync at once.
pub(crate) fn trash_one_held(item: &Path) -> Result<trash::Entry, String> {
    let (cancel, mut unsynced) = (AtomicBool::new(false), BTreeSet::new());
    let moved = trash_held(item, &cancel, &mut unsynced, &mut None, &mut None);
    hometrash::sync_folders(&mut unsynced);
    moved
}

// Puts a replaced item back below its held folder; what neither Trash can return in-process stays there for undo.
pub(crate) fn put_back(entry: &trash::Entry) -> Result<(), String> {
    homerestore::restore_from_home(entry)
        .or_else(|| topdirtrash::restore_from_topdir(entry))
        .unwrap_or_else(|| Err(NOT_RETURNED.to_string()))
}

#[cfg(test)]
pub(crate) mod test_hook {
    use super::*;

    // Both a folder's checks and a leaf's own steps land here, each under the name its asker was shown.
    type Swap = Box<dyn FnOnce() + Send>;
    static AFTER: Mutex<Vec<(PathBuf, usize, Swap)>> = Mutex::new(Vec::new());

    // Runs `swap` on the worker right after the nth step at `dest` passes, before that item's next write.
    pub(crate) fn after_check(dest: &Path, nth: usize, swap: impl FnOnce() + Send + 'static) {
        AFTER
            .lock()
            .unwrap()
            .push((dest.to_path_buf(), nth, Box::new(swap)));
    }

    pub(crate) fn passed(dest: &Path) {
        let dest = &*spelled(dest);
        let mut hooks = AFTER.lock().unwrap();
        let Some(at) = hooks.iter().position(|(path, ..)| path == dest) else {
            return;
        };
        hooks[at].1 -= 1;
        if hooks[at].1 == 0 {
            let (_, _, swap) = hooks.remove(at);
            drop(hooks);
            swap();
        }
    }
}
#[cfg(test)]
#[path = "destdir_tests.rs"]
mod tests;
