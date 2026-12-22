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
    // One prefix check: local and USB paths take exactly today's code past it.
    if super::gvfslist::is_gvfs(&flea::bytename::view(path)) {
        // The launcher's head start on this exact path; anything else takes today's gio path.
        if let Some(found) = prefetch.as_ref().and_then(|p| {
            crate::gvfsprefetch::adopt_matching_in(path, hidden, p, runtime().as_deref())
        }) {
            return Ok(found);
        }
        // Fall back to readdir if gio cannot list the directory.
        if let Ok(found) =
            super::gvfslist::list_via_gio(path, hidden, gio, super::gvfslist::GIO_TIMEOUT)
        {
            return Ok(found);
        }
    }
    let t = Instant::now();
    let mut l = Listing::new();
    scan_raw(path, hidden, &mut l)?;
    l.trim();
    Ok((l, t.elapsed().as_secs_f64() * 1000.0))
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

#[cfg(test)]
#[path = "scan_gh362_tests.rs"]
mod gh362_tests;

#[cfg(test)]
#[path = "scan_exact_tests.rs"]
mod exact_tests;

#[cfg(test)]
#[path = "scan_dot_hidden_tests.rs"]
mod dot_hidden_tests;
