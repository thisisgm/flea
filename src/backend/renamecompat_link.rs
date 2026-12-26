// No-clobber rename where renameat2 refuses the flag: a hard link first, a plain rename only on a mount without links.
use super::*;
use crate::backend::iomount::mountinfo;
use crate::backend::statx::fresh::{ask_nfs, Share};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::sync::atomic::AtomicU8;

const PROBE_TRIES: usize = 8;
static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);

enum LinkProbe {
    Supported,
    Unsupported,
    Inconclusive,
}

fn target_absent_or_err(to: &Path) -> Result<(), RenameFail> {
    match to.symlink_metadata() {
        Ok(_) => Err(RenameFail::Hard(io::Error::from_raw_os_error(EEXIST))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(RenameFail::Hard(e)),
    }
}

// Probe the original item after the target appeared absent.
fn check_eperm_collision(from: &Path, to: &Path) -> LinkProbe {
    #[cfg(test)]
    if let Some(server) = batch::fake::current() {
        server.others_step(to);
    }
    let Some(parent) = to.parent() else {
        return LinkProbe::Inconclusive;
    };
    let pid = std::process::id();
    for _ in 0..PROBE_TRIES {
        let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
        let probe = parent.join(format!(".flea-link-probe-{pid}-{seq}"));
        match probe_hard_link(from, &probe) {
            Ok(()) => {
                let _ = std::fs::remove_file(&probe);
                return LinkProbe::Supported;
            }
            Err(e) if e.raw_os_error() == Some(EEXIST) => continue,
            Err(e) if e.raw_os_error() == Some(EPERM) => match probe.symlink_metadata() {
                Ok(_) => continue,
                Err(se) if se.kind() == io::ErrorKind::NotFound => return LinkProbe::Unsupported,
                Err(_) => return LinkProbe::Inconclusive,
            },
            Err(_) => return LinkProbe::Inconclusive,
        }
    }
    LinkProbe::Inconclusive
}

// What the hard link step answers when it did not fail.
pub(super) enum Linked {
    Landed,
    // A mount without hard links answers this too, so a fresh file may tell which it was.
    Refused,
    // This one item cannot be linked; another may.
    NotThis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkSupport {
    Unknown,
    Supported,
    Unsupported,
}

#[derive(Default)]
pub(super) struct BatchLinks {
    support: AtomicU8,
    attempted: AtomicBool,
    // Held from the link to the unlink of one file. A folder takes one change at a time, so with eight workers an unlink would wait
    // behind the links of the others, and a newer file saved under the old name in that time would be deleted.
    pair: std::sync::Mutex<()>,
}

impl BatchLinks {
    pub(super) fn support(&self) -> LinkSupport {
        match self.support.load(Ordering::Acquire) {
            x if x == LinkSupport::Supported as u8 => LinkSupport::Supported,
            x if x == LinkSupport::Unsupported as u8 => LinkSupport::Unsupported,
            _ => LinkSupport::Unknown,
        }
    }

    // The first answer stays for the whole batch.
    pub(super) fn learn(&self, seen: LinkSupport) {
        let unknown = LinkSupport::Unknown as u8;
        let _ = self.support.compare_exchange(unknown, seen as u8, Ordering::Release, Ordering::Relaxed);
    }

    // After a refusal, at most once a batch. Only while no other link of the batch is under way: one that then works would prove this answer wrong too late.
    pub(super) fn ask_alone(&self, to: &Path) {
        if self.support() == LinkSupport::Unknown && !self.attempted.swap(true, Ordering::Relaxed) {
            self.learn(probe_fresh_link(to));
        }
    }
}

// A new regular file rules out link limits and type restrictions on the refused item. EPERM proves nothing about the mount: the local kernel refuses a link to a file that shows another owner (fs.protected_hardlinks), and a server may deny hidden names.
fn probe_fresh_link(to: &Path) -> LinkSupport {
    let Some(parent) = to.parent() else {
        return LinkSupport::Unknown;
    };
    let pid = std::process::id();
    let seq = PROBE_SEQ.fetch_add(1, Ordering::Relaxed);
    let src = parent.join(format!(".flea-link-probe-{pid}-{seq}-src"));
    let dst = parent.join(format!(".flea-link-probe-{pid}-{seq}-dst"));
    if create_probe(&src).is_err() {
        return LinkSupport::Unknown;
    }
    let support = match probe_hard_link(&src, &dst) {
        Ok(()) => {
            let _ = std::fs::remove_file(&dst);
            LinkSupport::Supported
        }
        Err(e) if matches!(e.raw_os_error(), Some(EOPNOTSUPP | ENOSYS)) => LinkSupport::Unsupported,
        Err(_) => LinkSupport::Unknown,
    };
    let _ = std::fs::remove_file(&src);
    support
}

fn create_probe(path: &Path) -> io::Result<std::fs::File> {
    #[cfg(test)]
    batch::fake::probe_create(path)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

fn share_of(dev: u64) -> Share {
    mountinfo().map_or(Share::Other, |mounts| Share::on(dev, &mounts))
}

// NFS links by a handle, which can be of a file that another computer moved aside. The old name goes only while the server
// has the linked file there; if not, the new name goes back and the file that is there now, if any, is linked.
fn take_old_name(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..PROBE_TRIES {
        let linked = to.symlink_metadata()?;
        if share_of(linked.dev()) != Share::Nfs {
            return std::fs::remove_file(from);
        }
        match ask_nfs(from) {
            Ok((_, ino)) if ino == linked.ino() => return std::fs::remove_file(from),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => std::fs::remove_file(to)?,
        }
        hard_link(from, to)?;
    }
    std::fs::remove_file(to).and(Err(io::ErrorKind::StaleNetworkFileHandle.into()))
}

// sshfs -o follow_symlinks calls a name free that holds a dangling link, and a plain rename would replace that link. mkdir(2)
// is answered for the name itself, and rmdir(2) takes nothing but that empty folder.
fn free_on_sshfs(to: &Path, dev: u64) -> Result<(), RenameFail> {
    if share_of(dev) != Share::Sshfs {
        return Ok(());
    }
    let asked = std::fs::create_dir(to).and_then(|()| std::fs::remove_dir(to));
    asked.map_err(|e| match e.raw_os_error() {
        Some(EPERM) => RenameFail::Hard(io::Error::from_raw_os_error(EEXIST)),
        _ => RenameFail::Hard(e),
    })
}

// Link, then unlink. A link that works is noted before the unlink, so a failed unlink does not lose it.
pub(super) fn link_step(from: &Path, to: &Path, batch: Option<&BatchLinks>) -> Result<Linked, RenameFail> {
    #[cfg(test)]
    let from = batch::fake::source(from);
    #[cfg(test)]
    let from = from.as_ref();
    #[cfg(test)]
    let _asks = batch::fake::asks();
    let _pair = batch.map(|batch| batch.pair.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(test)]
    let _links = batch::fake::pair();
    let link = match hard_link(from, to) {
        Ok(()) => {
            if let Some(batch) = batch {
                batch.learn(LinkSupport::Supported);
            }
            return take_old_name(from, to)
                .map(|()| Linked::Landed)
                .map_err(RenameFail::Hard);
        }
        Err(link) => link,
    };
    match link.raw_os_error() {
        Some(EOPNOTSUPP | ENOSYS) => Ok(Linked::Refused),
        Some(EMLINK | EXDEV | EINVAL) => Ok(Linked::NotThis),
        Some(EPERM) => {
            target_absent_or_err(to)?;
            match check_eperm_collision(from, to) {
                LinkProbe::Unsupported => {
                    target_absent_or_err(to)?;
                    Ok(Linked::Refused)
                }
                LinkProbe::Supported => Err(RenameFail::Hard(io::Error::from_raw_os_error(EEXIST))),
                LinkProbe::Inconclusive => Err(RenameFail::Hard(link)),
            }
        }
        _ => Err(RenameFail::Hard(link)),
    }
}

// rename_path for a mount that has refused the flag already, so it is not asked again. Both names are in one folder.
pub(super) fn rename_unflagged(from: &Path, to: &Path) -> Result<(), FleaError> {
    if is_same_item_for_move(from, to) {
        return case_twin_move(from, to);
    }
    match noreplace_fallback(from, to, false) {
        Ok(()) => Ok(()),
        Err(RenameFail::CopyEligible(_)) => {
            copy_then_remove_with(from, to, &AtomicBool::new(false), Source::Item)
        }
        Err(RenameFail::Hard(error)) => Err(from_io("rename", &to.exact_text(), &error)),
    }
}

// Files and symlinks link first, unless the caller knows that the mount has no links; the rest looks, then renames.
pub(super) fn noreplace_fallback(from: &Path, to: &Path, links: bool) -> Result<(), RenameFail> {
    let metadata = to.symlink_metadata();
    #[cfg(test)]
    let metadata = match FAIL_TARGET_STAT.with(|fail| fail.replace(None)) {
        Some(code) => Err(io::Error::from_raw_os_error(code)),
        None => metadata,
    };
    match metadata {
        Ok(_) => return Err(RenameFail::Hard(io::Error::from_raw_os_error(EEXIST))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(RenameFail::Hard(e)),
    }
    #[cfg(test)]
    if let Some(hook) = BEFORE_FALLBACK_LINK.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
    if let Ok(meta) = from.symlink_metadata()
        && (meta.is_file() || meta.is_symlink())
    {
        if links && matches!(link_step(from, to, None)?, Linked::Landed) {
            return Ok(());
        }
        free_on_sshfs(to, meta.dev())?;
    }
    plain_rename(from, to).map_err(|error| {
        if error.raw_os_error() == Some(EXDEV) || needs_copy_fallback(from, &error) {
            RenameFail::CopyEligible(error)
        } else {
            RenameFail::Hard(error)
        }
    })
}
