// The private copy of a font on a server: one bounded read, so the tables and magick never go back to the server.
use super::{file_metadata, open_font, verify_identity, CHANGED_FONT};
use crate::backend::iomount;
use crate::backend::mountinfo::MountTable;
use crate::backend::regfile::RegularFile;
use crate::error::io_message;
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Above 64 MiB one full remote read stops beating direct seeks; large CJK collections fit under it.
pub(super) const COPY_LIMIT: u64 = super::fontinfo::FONT_LIMIT;
const TOO_SLOW: &str = "that font takes too long to read";
const READERS_BUSY: &str = "Other font reads are still waiting. Try again.";
// Allow both surfaces on one mount and leave capacity for another mount after cancellation.
const MAX_READERS_PER_MOUNT: usize = 2;
const MAX_REMOTE_READERS: usize = 4;
type Readers = Mutex<[Option<PathBuf>; MAX_REMOTE_READERS]>;
static REMOTE_READERS: Readers = Mutex::new([const { None }; MAX_REMOTE_READERS]);

#[cfg(test)]
thread_local! {
    static TEST_READERS: std::cell::Cell<Option<&'static Readers>> = const {
        std::cell::Cell::new(None)
    };
}

struct ReaderSlot {
    readers: &'static Readers,
    index: usize,
}

impl ReaderSlot {
    fn claim(readers: &'static Readers, mount: PathBuf) -> Result<Self, &'static str> {
        let mut slots = readers.lock().unwrap_or_else(|err| err.into_inner());
        let index = slots.iter().position(Option::is_none).ok_or(READERS_BUSY)?;
        if slots
            .iter()
            .flatten()
            .filter(|key| key.as_path() == mount)
            .count()
            >= MAX_READERS_PER_MOUNT
        {
            return Err(READERS_BUSY);
        }
        slots[index] = Some(mount);
        Ok(Self { readers, index })
    }
}

impl Drop for ReaderSlot {
    fn drop(&mut self) {
        let mut slots = self.readers.lock().unwrap_or_else(|err| err.into_inner());
        slots[self.index] = None;
    }
}

pub(super) fn read_paced<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    silence: Duration,
    stop: impl Fn() -> bool + Copy + Send + 'static,
    read: impl FnOnce(&iomount::Pace) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let readers = &REMOTE_READERS;
    #[cfg(test)]
    let readers = TEST_READERS.with(|slot| slot.get()).unwrap_or(readers);
    iomount::call_paced_until_with_mount(path, table, "font", silence, &stop, move |mount| {
        let mount = mount.map(Path::to_path_buf);
        move |pace| {
            if pace.stopped() || stop() {
                return Err("cancelled".to_owned());
            }
            // The worker holds the slot even if the caller leaves.
            let _slot = mount
                .map(|mount| ReaderSlot::claim(readers, mount))
                .transpose()?;
            read(pace)
        }
    })
    .map_err(|e| e.msg)?
}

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

    pub(super) fn superseded(self) -> bool {
        self.newest.load(Ordering::Acquire) != self.order
    }

    pub(super) fn check(self) -> Result<(), String> {
        if self.superseded() {
            Err("cancelled".to_string())
        } else {
            Ok(())
        }
    }
}

// Silence can mark the mount stuck. The total deadline, byte cap and cancellation only end this copy.
struct Limits {
    silence: Duration,
    total: Duration,
    bytes: u64,
    turn: Turn,
}

pub(super) fn copy(
    font: &Path,
    expected: &Metadata,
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
    let expected = expected.clone();
    let before = expected.clone();
    copy_from(
        font,
        table,
        dir,
        limits,
        move |src| {
            let (reader, current) = open_font(src)?;
            verify_identity(&before, &current)?;
            Ok(reader)
        },
        move |reader, writer| verify_copy(reader, writer, &expected),
    )
}

fn verify_copy(reader: &RegularFile, writer: &File, expected: &Metadata) -> Result<(), String> {
    verify_identity(expected, &file_metadata(reader)?)?;
    if writer.metadata().map_err(|e| io_message(&e))?.len() != expected.len() {
        return Err(CHANGED_FONT.to_owned());
    }
    Ok(())
}

fn copy_from<R: Read>(
    font: &Path,
    table: &MountTable,
    dir: &Path,
    limits: Limits,
    open_src: impl FnOnce(&Path) -> Result<R, String> + Send + 'static,
    check_copy: impl FnOnce(&R, &File) -> Result<(), String> + Send + 'static,
) -> Result<PathBuf, String> {
    let dst = dir.join(staged_name(font));
    let (src, out) = (font.to_path_buf(), dst.clone());
    let expires = Instant::now() + limits.total;
    let stop = move || limits.turn.superseded() || Instant::now() >= expires;
    let result = read_paced(font, table, limits.silence, stop, move |pace| {
        let stopped = || pace.stopped() || stop();
        let check_active = || {
            if stopped() {
                Err("cancelled".to_owned())
            } else {
                Ok(())
            }
        };
        let mut reader = open_src(&src)?;
        check_active()?;
        let mut writer = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&out)
            .map_err(|e| io_message(&e))?;
        crate::backend::pdfcopy::copy_reader(
            &mut reader,
            &mut writer,
            &out,
            limits.bytes,
            &stopped,
            &|| pace.beat(),
        )?;
        let checked = check_active()
            .and_then(|()| check_copy(&reader, &writer))
            .and_then(|()| check_active());
        if checked.is_err() {
            let _ = fs::remove_file(&out);
        }
        checked
    });
    limits.turn.check()?;
    if Instant::now() >= expires {
        return Err(TOO_SLOW.to_owned());
    }
    result?;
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
