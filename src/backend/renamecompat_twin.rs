// A rename that changes only the case of a name, on a drive that takes both spellings for one item.
use super::{rename_inner, Landed, STRANDED};
#[cfg(test)]
use super::{EIO, FAIL_TWIN_BACK, FAIL_TWIN_FORWARD};
use crate::backend::undo::ItemIdentity;
use crate::error::{FleaError, from_io};
#[cfg(test)]
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

// How many temp sibling names a case twin tries before giving up rather than looping forever.
const CASE_TRIES: usize = 100;
// One number per twin, so two twins that move at the same time never meet on one temp name.
static CASE_SEQ: AtomicU64 = AtomicU64::new(0);

// A case twin moves via a temp sibling, so undo and redo share the path the rename took.
pub(crate) fn case_twin_move(from: &Path, to: &Path) -> Result<(), FleaError> {
    case_twin_move_with_retry(from, to, None, &mut true).map(|_| ())
}

pub(super) fn case_twin_move_with_retry(from: &Path, to: &Path, expected: Option<&ItemIdentity>, retry_safe: &mut bool) -> Result<Option<Landed>, FleaError> {
    let current = from.symlink_metadata().map(|meta| ItemIdentity::record(&meta))
        .map_err(|e| from_io("rename", &from.to_string_lossy(), &e))?;
    if expected.is_some_and(|expected| !expected.unchanged_for_move(&current)) {
        return Err(replaced(from));
    }
    let parent = from.parent().unwrap_or(Path::new("/"));
    let twin = CASE_SEQ.fetch_add(1, Ordering::Relaxed);
    for n in 0..CASE_TRIES {
        let temp = parent.join(format!(".flea-case-{}-{}-{}", std::process::id(), twin, n));
        if temp.symlink_metadata().is_ok() {
            continue;
        }
        let first = match rename_inner(from, &temp, Some(&current), retry_safe) {
            Ok(first) => first,
            Err(error) => return Err(if error.where_ == STRANDED { kept_temp(&temp, from, error) } else { error }),
        };
        let temporary = temp.symlink_metadata().map(|meta| ItemIdentity::record(&meta)).ok();
        let Some(temporary) = temporary.filter(|now| match &first {
            Some(landed) => landed.item.unchanged_for_move(now),
            None => current.unedited(now),
        }) else {
            *retry_safe = false;
            return Err(kept_temp(&temp, from, replaced(&temp)));
        };
        if to.symlink_metadata().is_ok() {
            // A hardlink twin is a real second name, so the temp goes back and the rename is refused.
            if let Err(back) = move_back(&temp, from, &temporary, retry_safe) {
                *retry_safe = false;
                return Err(kept_temp(&temp, from, back));
            }
            return Err(FleaError { where_: "rename".to_string(), path: from.to_string_lossy().to_string(), msg: "an item with that name is already here".to_string() });
        }
        #[cfg(test)]
        if let Some(hook) = AFTER_FIRST.with(|slot| slot.take()) {
            hook(&temp);
        }
        return match move_forward(&temp, to, Some(&temporary), retry_safe) {
            Ok(published) => Ok(published),
            Err(error) => {
                if let Err(back) = move_back(&temp, from, &temporary, retry_safe) {
                    *retry_safe = false;
                    return Err(kept_temp(&temp, from, back));
                }
                Err(error)
            }
        };
    }
    Err(FleaError { where_: "rename".to_string(), path: from.to_string_lossy().to_string(), msg: "an item with that name is already here".to_string() })
}

// The move-back a twin strands on, injectable in tests so a failed restore needs no sick filesystem.
fn move_back(temp: &Path, from: &Path, expected: &ItemIdentity, retry_safe: &mut bool) -> Result<Option<Landed>, FleaError> {
    #[cfg(test)]
    if FAIL_TWIN_BACK.with(|flag| flag.replace(false)) {
        return Err(from_io("rename", &from.to_string_lossy(), &io::Error::from_raw_os_error(EIO)));
    }
    if !temp.symlink_metadata().is_ok_and(|meta| expected.unchanged_for_move(&ItemIdentity::record(&meta))) {
        return Err(replaced(temp));
    }
    rename_inner(temp, from, Some(expected), retry_safe)
}

// The forward step a twin strands on, injectable in tests like the move-back beside it.
fn move_forward(temp: &Path, to: &Path, expected: Option<&ItemIdentity>, retry_safe: &mut bool) -> Result<Option<Landed>, FleaError> {
    #[cfg(test)]
    if FAIL_TWIN_FORWARD.with(|flag| flag.replace(false)) {
        return Err(from_io("rename", &to.to_string_lossy(), &io::Error::from_raw_os_error(EIO)));
    }
    rename_inner(temp, to, expected, retry_safe)
}

// A test fails the next twin move-back, so the kept-temp error needs no unwritable parent.
#[cfg(test)]
pub fn test_fail_twin_back() {
    FAIL_TWIN_BACK.with(|flag| flag.set(true));
}

// A test fails the next twin forward step, so the stranded forward arm needs no sick filesystem.
#[cfg(test)]
pub(super) fn test_fail_twin_forward() {
    FAIL_TWIN_FORWARD.with(|flag| flag.set(true));
}

fn replaced(at: &Path) -> FleaError {
    FleaError {
        where_: "rename".into(),
        path: at.to_string_lossy().into(),
        msg: "the moved item was replaced, so it was left in place".into(),
    }
}

// A stranded twin answers its own kind with the source path, so the rename request closes and msg names the temp leaf.
fn kept_temp(temp: &Path, from: &Path, back: FleaError) -> FleaError {
    FleaError { where_: STRANDED.to_string(), path: from.to_string_lossy().to_string(), msg: format!("the file was left as {} in this folder: {}", temp.file_name().unwrap_or_default().to_string_lossy(), back.msg) }
}

#[cfg(test)]
type FirstHop = Box<dyn FnOnce(&Path)>;

#[cfg(test)]
thread_local! {
    static AFTER_FIRST: std::cell::Cell<Option<FirstHop>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[path = "renamecompat_twin_tests.rs"]
mod tests;
