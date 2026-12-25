// No-clobber rename where renameat2 refuses the flag: a hard link first, a plain rename only on a mount without links.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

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

// Probe whether the destination mount supports hard links when link(2) answers EPERM with the target absent.
fn probe_link_support(from: &Path, to: &Path) -> LinkProbe {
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

// Files and symlinks link first; on EPERM with the target absent, a sibling probe separates linkless FUSE mounts from sshfs collisions.
pub(super) fn noreplace_fallback(from: &Path, to: &Path) -> Result<(), RenameFail> {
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
    if from
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() || m.file_type().is_symlink())
    {
        match hard_link(from, to) {
            Ok(()) => return std::fs::remove_file(from).map_err(RenameFail::Hard),
            Err(link) => match link.raw_os_error() {
                Some(EOPNOTSUPP | ENOSYS | EMLINK | EXDEV | EINVAL) => {}
                Some(EPERM) => {
                    target_absent_or_err(to)?;
                    match probe_link_support(from, to) {
                        LinkProbe::Unsupported => target_absent_or_err(to)?,
                        LinkProbe::Supported => {
                            return Err(RenameFail::Hard(io::Error::from_raw_os_error(EEXIST)));
                        }
                        LinkProbe::Inconclusive => return Err(RenameFail::Hard(link)),
                    }
                }
                _ => return Err(RenameFail::Hard(link)),
            },
        }
    }
    plain_rename(from, to).map_err(|error| {
        if error.raw_os_error() == Some(EXDEV) || needs_copy_fallback(from, &error) {
            RenameFail::CopyEligible(error)
        } else {
            RenameFail::Hard(error)
        }
    })
}
