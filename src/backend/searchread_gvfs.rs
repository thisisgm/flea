// GVFS directory reads for search: gio list with an idle timeout and immediate child kill on cancel.
use super::super::{gvfslist, iomount, scan, scan::dot_hidden};
use super::{is_hidden, Directory, EntryKind, GioStat, RowFlags};
use flea::bytename::ExactText as _;
use std::cell::Cell;
use std::ffi::OsStr;
use std::io::{Error, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};

const DOT_HIDDEN_MAX_BYTES: u64 = 64 * 1024;

pub(in crate::backend) enum GvfsRead {
    Done(Directory),
    Fallback,
    TimedOut(Error),
    Failed(Error),
}

pub(in crate::backend) fn gvfs_class_in(dir: &Path, body: &str) -> Option<&'static str> {
    if let Some(class) = super::super::extclass::gvfs_class(dir) {
        return Some(class);
    }
    let roots = flea::gvfs_paths::roots_from_mountinfo(body);
    let text = dir.exact_text();
    let (_, rel) = flea::gvfs_paths::split_in(&text, &roots)?;
    let share = rel.split('/').next().filter(|n| !n.is_empty())?;
    let lower = share.to_ascii_lowercase();
    if lower.starts_with("mtp:") || lower.starts_with("gphoto2:") || lower.starts_with("afc:") {
        Some("phone")
    } else {
        Some("network")
    }
}

impl Directory {
    pub(in crate::backend) fn has_gio(&self) -> bool {
        !self.gio_stats.is_empty()
    }

    pub(in crate::backend) fn visible_entries_gio(
        &self,
        show_hidden: bool,
    ) -> impl Iterator<Item = (&OsStr, RowFlags, Option<GioStat>, &str)> {
        self.typed_entries()
            .enumerate()
            .filter_map(move |(idx, (name, kind))| {
                let rule_hidden = self
                    .dot_hidden
                    .as_ref()
                    .is_some_and(|h| h.contains(name.as_bytes()));
                if !(show_hidden || (!rule_hidden && !is_hidden(name))) {
                    return None;
                }
                let mut flags = RowFlags::new(kind == EntryKind::Directory, rule_hidden);
                if kind == EntryKind::Symlink {
                    flags.0 |= RowFlags::SYMLINK;
                }
                let target = self
                    .gio_targets
                    .binary_search_by_key(&(idx as u32), |(i, _)| *i)
                    .ok()
                    .map(|at| self.gio_targets[at].1.as_str())
                    .unwrap_or("");
                Some((name, flags, self.gio_stats.get(idx).copied(), target))
            })
    }

    fn push_gio(
        &mut self,
        bytes: &[u8],
        kind: EntryKind,
        stat: GioStat,
        target: String,
    ) -> std::result::Result<(), &'static str> {
        let index = u32::try_from(self.spans.len()).map_err(|_| "capacity")?;
        self.gio_stats.try_reserve(1).map_err(|_| "allocation")?;
        if !target.is_empty() {
            self.gio_targets.try_reserve(1).map_err(|_| "allocation")?;
        }
        self.push(bytes, kind)?;
        self.gio_stats.push(stat);
        if !target.is_empty() {
            self.gio_targets.push((index, target));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(in crate::backend) fn read_gvfs(
    dir: &Path,
    body: &str,
    gio: &str,
    timeout: Duration,
    cancel: impl Fn() -> bool,
) -> std::io::Result<Directory> {
    match read_gvfs_deadline(dir, body, gio, timeout, None, cancel) {
        GvfsRead::Done(read) => Ok(read),
        GvfsRead::TimedOut(err) | GvfsRead::Failed(err) => Err(err),
        GvfsRead::Fallback => Err(Error::other("gio fallback")),
    }
}

pub(in crate::backend) fn read_gvfs_deadline(
    dir: &Path,
    body: &str,
    gio: &str,
    timeout: Duration,
    total_deadline: Option<Instant>,
    cancel: impl Fn() -> bool,
) -> GvfsRead {
    read_gvfs_rows(dir, body, gio, timeout, total_deadline, |_| cancel())
}

// The same read, whose cancel hears how many rows have come so far.
pub(in crate::backend) fn read_gvfs_rows(
    dir: &Path,
    body: &str,
    gio: &str,
    timeout: Duration,
    total_deadline: Option<Instant>,
    cancel: impl Fn(usize) -> bool,
) -> GvfsRead {
    let mut out = Directory::default();
    if cancel(0) {
        out.partial = Some("cancelled");
        return GvfsRead::Done(out);
    }
    let mount = iomount::mount_key(dir, body);
    let timeout_err = || {
        Error::new(
            ErrorKind::TimedOut,
            format!("{} is not responding.", mount.display()),
        )
    };
    let expired = || total_deadline.is_some_and(|at| Instant::now() >= at);
    if expired() || iomount::is_stuck(&mount, iomount::STUCK_TTL) {
        return GvfsRead::TimedOut(timeout_err());
    }
    let call_timeout = match total_deadline {
        Some(at) => match at.checked_duration_since(Instant::now()) {
            Some(rem) if !rem.is_zero() => timeout.min(rem),
            _ => {
                iomount::mark_stuck(&mount);
                return GvfsRead::TimedOut(timeout_err());
            }
        },
        None => timeout,
    };
    let dir_text = dir.exact_text();
    let (rows, counted) = (Cell::new(0), Cell::new(0));
    let stop = |text: &[u8]| {
        let new = text.get(counted.replace(text.len())..).unwrap_or_default();
        rows.set(rows.get() + new.iter().filter(|b| **b == b'\n').count());
        cancel(rows.get()) || expired()
    };
    let (bytes, rules_deadline) =
        match gvfslist::raw_output_before(&dir_text, gio, call_timeout, Some(&stop)) {
            Ok((bytes, deadline)) => {
                iomount::clear_stuck(&mount);
                let deadline = total_deadline.map_or(deadline, |at| deadline.min(at));
                (bytes, deadline)
            }
            Err(gvfslist::GioListError::Cancelled) => {
                if !cancel(rows.get()) && expired() {
                    #[cfg(test)]
                    tests::DEADLINE_ROWS.set(Some(rows.get()));
                    iomount::mark_stuck(&mount);
                    return GvfsRead::TimedOut(timeout_err());
                }
                out.partial = Some("cancelled");
                return GvfsRead::Done(out);
            }
            Err(gvfslist::GioListError::TimedOut) => {
                iomount::mark_stuck(&mount);
                return GvfsRead::TimedOut(timeout_err());
            }
            Err(gvfslist::GioListError::NotStarted(_) | gvfslist::GioListError::Unreadable(_)) => {
                return GvfsRead::Fallback;
            }
            Err(failed) => {
                if gvfs_class_in(dir, body) == Some("phone") {
                    return GvfsRead::Fallback;
                }
                if let gvfslist::GioListError::Exited { ref stderr, .. } = failed {
                    let reason = scan::stderr_reason(stderr, &dir_text);
                    if reason.contains("No such file or directory") || reason.contains("Not Found") {
                        return GvfsRead::Failed(Error::from_raw_os_error(2));
                    }
                    if reason.contains("Not a directory") {
                        return GvfsRead::Failed(Error::from_raw_os_error(20));
                    }
                }
                return GvfsRead::Failed(Error::other(failed.to_string()));
            }
        };
    let Ok(text) = String::from_utf8(bytes) else {
        return GvfsRead::Fallback;
    };
    let mut has_dot_hidden = false;
    for line in text.lines().filter(|l| !l.is_empty()) {
        if cancel(out.len()) {
            out.partial = Some("cancelled");
            return GvfsRead::Done(out);
        }
        if expired() {
            iomount::mark_stuck(&mount);
            return GvfsRead::TimedOut(timeout_err());
        }
        let Ok(row) = gvfslist::parse_raw_line(line) else {
            return GvfsRead::Fallback;
        };
        if row.name.is_empty()
            || row.name == b"."
            || row.name == b".."
            || row.name.contains(&b'/')
            || row.name.contains(&b'\0')
        {
            continue;
        }
        has_dot_hidden |= row.name == dot_hidden::NAME.as_bytes()
            && row.kind == gvfslist::RowKind::Regular
            && row.size <= DOT_HIDDEN_MAX_BYTES;
        let kind = match row.kind {
            gvfslist::RowKind::Directory => EntryKind::Directory,
            gvfslist::RowKind::Symlink => EntryKind::Symlink,
            _ => EntryKind::Other,
        };
        let stat = GioStat {
            mode: row.mode,
            size: row.size,
            mtime: row.mtime,
        };
        if let Err(reason) = out.push_gio(&row.name, kind, stat, row.target) {
            out.partial = Some(reason);
            return GvfsRead::Done(out);
        }
    }
    if has_dot_hidden && !cancel(out.len()) {
        if expired() {
            iomount::mark_stuck(&mount);
            return GvfsRead::TimedOut(timeout_err());
        }
        out.dot_hidden = gvfslist::read_rules_with_body(dir, body, rules_deadline);
    }
    GvfsRead::Done(out)
}

#[cfg(test)]
#[path = "searchread_gvfs_tests.rs"]
mod tests;
