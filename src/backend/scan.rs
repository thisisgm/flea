use crate::backend::listing::Listing;
use crate::error::FleaError;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::Instant;

#[path = "dot_hidden.rs"]
pub(crate) mod dot_hidden;
#[path = "scan_raw.rs"]
pub(super) mod raw;
use raw::scan_raw;
pub(crate) use raw::{S_IFMT, S_IFREG};

// Phase 1 stats only typeless entries, d_type is free.
pub fn scan(path: &str, hidden: bool) -> Result<(Listing, f64), FleaError> {
    #[cfg(test)]
    super::scanhold::held(path, super::scanhold::Stage::Read);
    // The gvfs check first, so a local listing never reads the prefetch environment or the gio name.
    if !super::gvfslist::is_gvfs(&flea::bytename::view(path)) {
        return scan_with(path, hidden, None, "gio");
    }
    scan_with(
        path,
        hidden,
        crate::gvfsprefetch::env_prefetch(),
        &super::gvfslist::gio_bin(),
    )
}

// Split so a test can name the prefetch and the gio binary without touching this process's environment.
pub fn scan_with(
    path: &str,
    hidden: bool,
    prefetch: Option<crate::gvfsprefetch::Prefetch>,
    gio: &str,
) -> Result<(Listing, f64), FleaError> {
    scan_in(
        path,
        hidden,
        prefetch,
        gio,
        &crate::gvfsprefetch::runtime_dir,
    )
}

// The runtime dir rides in as a getter, read only for a gvfs path, so a test names it too.
pub(crate) fn scan_in(
    path: &str,
    hidden: bool,
    prefetch: Option<crate::gvfsprefetch::Prefetch>,
    gio: &str,
    runtime: &dyn Fn() -> Option<std::path::PathBuf>,
) -> Result<(Listing, f64), FleaError> {
    scan_in_timeout(
        path,
        hidden,
        prefetch,
        gio,
        runtime,
        super::gvfslist::GIO_TIMEOUT,
    )
}

pub(crate) fn scan_in_timeout(
    path: &str,
    hidden: bool,
    prefetch: Option<crate::gvfsprefetch::Prefetch>,
    gio: &str,
    runtime: &dyn Fn() -> Option<std::path::PathBuf>,
    gio_timeout: std::time::Duration,
) -> Result<(Listing, f64), FleaError> {
    use super::gvfslist::GioListError;
    // One prefix check: local and USB paths take exactly today's code past it.
    let view = flea::bytename::view(path);
    if super::gvfslist::is_gvfs(&view) {
        // The launcher's head start on this exact path; anything else takes today's gio path.
        if let Some(found) = prefetch.as_ref().and_then(|p| {
            crate::gvfsprefetch::adopt_matching_in(path, hidden, p, runtime().as_deref())
        }) {
            return Ok(found);
        }
        match super::gvfslist::list_via_gio(path, hidden, gio, gio_timeout) {
            Ok(found) => return Ok(found),
            // Spawn failure or unreadable output after gio exited 0 keeps the mounted fallback.
            Err(GioListError::NotStarted(_) | GioListError::Unreadable(_)) => {}
            // Never fall through to gvfsd-fuse on a GVFS network mount where a dead link can wedge in D-state.
            Err(err) if super::extclass::gvfs_class(&view) == Some("network") => {
                return Err(FleaError {
                    where_: "scan".to_string(),
                    path: path.to_string(),
                    msg: gvfs_error_message(&view, path, &err),
                });
            }
            Err(_) => {}
        }
    }
    let t = Instant::now();
    let mut l = Listing::new();
    let scanned = scan_raw(path, hidden, &mut l)?;
    l.trim();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    l.read_ms = Some(ms);
    l.read_rows = scanned;
    Ok((l, ms))
}

// Strip the "gio: <target>: " prefix so a folder name cannot spoof error classification.
pub(crate) fn stderr_reason<'a>(stderr: &'a str, path: &str) -> &'a str {
    let line = stderr.lines().next().unwrap_or(stderr).trim();
    if let Some(rest) = line.strip_prefix("gio: ") {
        if let Some(after) = rest.strip_prefix(path).and_then(|s| s.strip_prefix(": ")) {
            return after;
        }
        return rest.split_once(": ").map_or("", |(_, after)| after);
    }
    line
}

fn classify_stderr_reason(reason: &str) -> Option<String> {
    use std::io::{Error, ErrorKind};
    if reason.contains("Permission denied")
        || reason.contains("Forbidden")
        || reason.contains("Unauthorized")
    {
        Some(crate::error::io_message(&Error::from(
            ErrorKind::PermissionDenied,
        )))
    } else if reason.contains("No such file or directory") || reason.contains("Not Found") {
        Some(crate::error::io_message(&Error::from(ErrorKind::NotFound)))
    } else if reason.contains("Not a directory") {
        Some(crate::error::io_message(&Error::from_raw_os_error(20)))
    } else {
        None
    }
}

// Read the first directory entry, not only opendir: gvfsd-fuse succeeds on vfs_opendir and reports EACCES on getdents.
fn probe_first_entry<I, T>(open: impl FnOnce() -> std::io::Result<I>) -> Option<std::io::Error>
where
    I: Iterator<Item = std::io::Result<T>>,
{
    open().and_then(|mut rows| rows.next().transpose()).err()
}

// One bounded opendir+readdir probe when gio exited non-zero with unrecognized or localized text; never called after a timeout.
fn probe_gvfs_error(path: &std::path::Path) -> Option<std::io::Error> {
    let body = super::mountinfo::read_body();
    let dir = path.to_path_buf();
    super::iomount::call_with(
        path,
        &body,
        "scan",
        super::iomount::CALL_DEADLINE,
        super::iomount::STUCK_TTL,
        move || probe_first_entry(|| fs::read_dir(&dir)),
    )
    .ok()
    .flatten()
}

fn gvfs_error_message(
    view: &std::path::Path,
    path: &str,
    err: &super::gvfslist::GioListError,
) -> String {
    gvfs_error_message_with(view, path, err, probe_gvfs_error)
}

fn gvfs_error_message_with(
    view: &std::path::Path,
    path: &str,
    err: &super::gvfslist::GioListError,
    probe: impl FnOnce(&std::path::Path) -> Option<std::io::Error>,
) -> String {
    use super::gvfslist::GioListError;
    use std::io::{Error, ErrorKind};
    match err {
        GioListError::TimedOut => crate::error::io_message(&Error::from(ErrorKind::TimedOut)),
        GioListError::Exited { stderr, .. } => {
            if let Some(msg) = classify_stderr_reason(stderr_reason(stderr, path)) {
                return msg;
            }
            if let Some(io_err) = probe(view) {
                return crate::error::io_message(&io_err);
            }
            "could not list the folder".to_string()
        }
        GioListError::NotStarted(_)
        | GioListError::WaitFailed(_)
        | GioListError::Cancelled
        | GioListError::Unreadable(_) => "could not list the folder".to_string(),
    }
}

// The st_mode of a path whose listing failed. The stat outlives the denial: /root answers mode
// 0o40750 to anyone while opendir on it is refused, which is what lets a denied pane draw the
// directory's own permission string instead of nothing. Zero when the stat failed too, and a real
// st_mode always carries its file-type bits, so zero can only mean "I could not look".
pub fn mode_of(path: &str) -> u32 {
    #[cfg(test)]
    super::scanhold::held(path, super::scanhold::Stage::Mode);
    match fs::metadata(flea::bytename::text_path(path)) {
        Ok(m) => m.mode(),
        Err(_) => 0,
    }
}

// A mounted share is asked for its mode only when its server just answered, because a dead one holds the stat for good.
pub fn mode_after(path: &str, error: &FleaError) -> u32 {
    use std::io::{Error, ErrorKind};
    let answered = error.msg == crate::error::io_message(&Error::from(ErrorKind::PermissionDenied));
    if !answered && super::extclass::gvfs_class(&flea::bytename::view(path)) == Some("network") {
        return 0;
    }
    mode_of(path)
}

#[cfg(test)]
#[path = "scan_gh362_tests.rs"]
mod gh362_tests;

#[cfg(test)]
#[path = "scan_exact_tests.rs"]
mod exact_tests;

#[cfg(test)]
#[path = "scan_dot_hidden_tests.rs"]
mod dot_hidden_tests;

#[cfg(test)]
#[path = "scan_gvfs_tests.rs"]
mod gvfs_tests;
