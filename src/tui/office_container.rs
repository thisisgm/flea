//! Validate container bytes through the descriptor already held by the Office worker.
use std::{fs::File, os::unix::fs::FileExt, path::Path};

pub fn real(file: &File, path: &Path, size: u64) -> bool {
    flea::ui_logic_doc_preview::office_sniff::is_real_container(
        &path.to_string_lossy(),
        size,
        &mut |at, length| {
            let mut bytes = vec![0; length];
            let read = file.read_at(&mut bytes, at).ok()?;
            bytes.truncate(read);
            Some(bytes)
        },
    )
}

#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{atomic::AtomicBool, Arc};

pub(super) type Gate = Option<Arc<AtomicBool>>;
// Test seam: a held open or sniff read waits for the test's gate, bounded so a failing run still ends.
#[cfg(test)]
pub(super) fn hold(gate: &Gate) {
    let Some(gate) = gate else { return };
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !gate.load(Ordering::Relaxed) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[cfg(not(test))]
pub(super) fn hold(_: &Gate) {}
