// The private copy of a font on a server: one bounded read, so the tables and magick never go back to the server.
use crate::backend::iomount;
use crate::backend::mountinfo::MountTable;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

// Above 64 MiB one full remote read stops beating direct seeks; large CJK collections fit under it.
pub(super) const COPY_LIMIT: u64 = 64 * 1024 * 1024;
const TOO_SLOW: &str = "that font takes too long to read";

// One request's place in line; a later request for the same viewer supersedes it.
#[derive(Clone, Copy)]
pub struct Turn {
    newest: &'static AtomicU64,
    order: u64,
}

impl Turn {
    pub(super) fn take(newest: &'static AtomicU64) -> Turn {
        let order = newest.fetch_add(1, Ordering::AcqRel) + 1;
        Turn { newest, order }
    }

    fn superseded(self) -> bool {
        self.newest.load(Ordering::Acquire) != self.order
    }
}

// Silence marks the mount stuck. The other three only end this copy, since the server still answers.
struct Limits {
    silence: Duration,
    total: Duration,
    bytes: u64,
    turn: Turn,
}

pub(super) fn copy(
    font: &Path,
    table: &MountTable,
    dir: &Path,
    turn: Turn,
) -> Result<PathBuf, String> {
    let limits = Limits {
        silence: iomount::CALL_DEADLINE,
        total: iomount::BULK_DEADLINE,
        bytes: COPY_LIMIT,
        turn,
    };
    copy_from(font, table, dir, limits, |src| {
        crate::backend::regfile::open_if_regular(src, libc::O_NOFOLLOW)
            .map_err(|e| crate::error::io_message(&e))
    })
}

fn copy_from<R: Read>(
    font: &Path,
    table: &MountTable,
    dir: &Path,
    limits: Limits,
    open_src: impl FnOnce(&Path) -> Result<R, String> + Send + 'static,
) -> Result<PathBuf, String> {
    let dst = dir.join(staged_name(font));
    let (src, out) = (font.to_path_buf(), dst.clone());
    let expires = Instant::now() + limits.total;
    iomount::call_paced_in(font, table, "font", limits.silence, move |pace| {
        let late = || Instant::now() >= expires;
        let stopped = || pace.stopped() || limits.turn.superseded() || late();
        let mut reader = open_src(&src)?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&out)
            .map_err(|e| crate::error::io_message(&e))?;
        crate::backend::pdfcopy::copy_reader(
            &mut reader,
            &mut writer,
            &out,
            limits.bytes,
            &stopped,
            &|| pace.beat(),
        )
        .map_err(|msg| if late() { TOO_SLOW.to_string() } else { msg })
    })
    .map_err(|e| e.msg)??;
    Ok(dst)
}

fn staged_name(font: &Path) -> &'static str {
    match font.extension().and_then(|e| e.to_str()) {
        Some(e) if e.eq_ignore_ascii_case("otf") => "staged.otf",
        Some(e) if e.eq_ignore_ascii_case("ttc") => "staged.ttc",
        _ => "staged.ttf",
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
