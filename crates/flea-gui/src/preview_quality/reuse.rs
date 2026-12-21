//! The last refined pictures are kept for going back to a file, and source decodes are counted.
use gpui::RenderImage;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type Identity = crate::g2::quick_look_overlay::photo_source::Identity;
type Kept = (
    PathBuf,
    (u64, i64),
    (u32, u32),
    Arc<RenderImage>,
    Option<Identity>,
);
static KEPT: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());
#[cfg(test)]
pub(super) static KEEP_GATE: Mutex<()> = Mutex::new(());
const KEPT_PICTURES: usize = 8;
const KEPT_BYTES: usize = 8 << 20;
static DECODES: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());
const LEDGER: usize = 64;

#[cfg(test)]
thread_local! {
    pub(crate) static IDENTITY_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn file_identity(path: &Path) -> Option<Identity> {
    #[cfg(test)]
    IDENTITY_READS.set(IDENTITY_READS.get() + 1);
    // Protocol paths may encode exact name bytes, so restore them before stat.
    let path = path
        .to_str()
        .map_or(std::borrow::Cow::Borrowed(path), flea::bytename::text_path);
    path.metadata()
        .ok()
        .map(|meta| crate::g2::quick_look_overlay::photo_source::identity(&meta))
}

fn bytes(image: &RenderImage) -> usize {
    (0..)
        .map_while(|frame| image.as_bytes(frame))
        .fold(0usize, |total, pixels| total.saturating_add(pixels.len()))
}

/// Keeps the newest refined picture of a file version, the last eight within the byte budget, so going back draws it again.
pub(crate) fn keep(
    path: &Path,
    version: (u64, i64),
    size: (u32, u32),
    image: &Arc<RenderImage>,
    identity: Option<Identity>,
) -> bool {
    #[cfg(test)]
    let _guard = KEEP_GATE.lock().unwrap_or_else(|err| err.into_inner());
    keep_locked(path, version, size, image, identity)
}

pub(super) fn keep_locked(
    path: &Path,
    version: (u64, i64),
    size: (u32, u32),
    image: &Arc<RenderImage>,
    identity: Option<Identity>,
) -> bool {
    let current = file_identity(path);
    let unchanged = current.is_some() && current == identity;
    if let Ok(mut kept) = KEPT.lock() {
        if !unchanged || bytes(image) > KEPT_BYTES {
            kept.retain(|(at, _, _, _, stamp)| at != path || *stamp == current);
            return unchanged;
        }
        kept.retain(|(at, ..)| at != path);
        kept.push_back((path.to_path_buf(), version, size, image.clone(), identity));
        while kept.len() > KEPT_PICTURES
            || kept.iter().map(|k| bytes(&k.3)).sum::<usize>() > KEPT_BYTES
        {
            kept.pop_front();
        }
    }
    unchanged
}

pub(crate) fn has_kept(path: &Path, version: (u64, i64)) -> bool {
    KEPT.lock().is_ok_and(|kept| {
        kept.iter()
            .any(|(at, held, ..)| at == path && *held == version)
    })
}

/// The kept picture of this file version and the device size it was drawn for.
pub(crate) fn kept(path: &Path, version: (u64, i64)) -> Option<((u32, u32), Arc<RenderImage>)> {
    let mut kept = KEPT.lock().ok()?;
    let index = kept
        .iter()
        .position(|(at, held, ..)| at == path && *held == version)?;
    let entry = kept.remove(index)?;
    let result = (entry.2, entry.3.clone());
    kept.push_back(entry);
    Some(result)
}

/// Runs on the decode worker with an identity read from the live file.
pub(super) fn recall(
    path: &Path,
    version: (u64, i64),
    size: (u32, u32),
    identity: Identity,
) -> Option<Arc<RenderImage>> {
    let mut kept = KEPT.lock().ok()?;
    let index = kept.iter().position(|(at, held, dimensions, _, stamp)| {
        at == path && *held == version && *dimensions == size && *stamp == Some(identity)
    })?;
    let entry = kept.remove(index)?;
    let image = entry.3.clone();
    kept.push_back(entry);
    Some(image)
}

/// One read of a source file's pixels, for the decodes-per-open reader.
pub(crate) fn decoded(path: &Path) {
    if let Ok(mut ledger) = DECODES.lock() {
        if ledger.len() == LEDGER {
            ledger.pop_front();
        }
        ledger.push_back(path.to_path_buf());
    }
}

/// How many of the last decodes read `path`.
pub(crate) fn decodes(path: &Path) -> usize {
    DECODES
        .lock()
        .map_or(0, |ledger| ledger.iter().filter(|at| *at == path).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_uses_the_row_version_after_the_path_disappears() {
        let root = crate::preview_quality::tests::Root::new();
        let path = root.0.join("kept.jpg");
        std::fs::write(&path, b"source").unwrap();
        let picture = Arc::new(RenderImage::from_bgra(1, 1, vec![255; 4]).unwrap());
        let version = (6, 42);
        let _guard = KEEP_GATE.lock().unwrap_or_else(|err| err.into_inner());
        assert!(keep_locked(
            &path,
            version,
            (1, 1),
            &picture,
            file_identity(&path)
        ));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(file_identity(&path), None);
        let (_, recalled) = kept(&path, version).unwrap();
        assert!(Arc::ptr_eq(&recalled, &picture));
        assert!(kept(&path, (6, 43)).is_none());
    }

    fn source(root: &crate::preview_quality::tests::Root, name: &str) -> (PathBuf, Identity) {
        let path = root.0.join(name);
        std::fs::write(&path, b"source").unwrap();
        let identity = file_identity(&path).unwrap();
        (path, identity)
    }

    fn picture(size: (u32, u32)) -> Arc<RenderImage> {
        let len = size.0 as usize * size.1 as usize * 4;
        Arc::new(RenderImage::from_bgra(size.0, size.1, vec![255; len]).unwrap())
    }

    #[test]
    fn perf_list_grid_reuse_recalls_five_mib() {
        let root = crate::preview_quality::tests::Root::new();
        let (path, identity) = source(&root, "kept.jpg");
        let size = (1280, 1024);
        let version = (6, 42);
        let picture = picture(size);
        let _guard = KEEP_GATE.lock().unwrap_or_else(|err| err.into_inner());
        assert!(keep_locked(&path, version, size, &picture, Some(identity)));
        let recalled = recall(&path, version, size, identity).expect("5 MiB preview was not kept");
        assert!(Arc::ptr_eq(&recalled, &picture));
    }

    #[test]
    fn perf_list_grid_reuse_evicts_older_five_mib_picture() {
        let root = crate::preview_quality::tests::Root::new();
        let (older, older_id) = source(&root, "older.jpg");
        let (newer, newer_id) = source(&root, "newer.jpg");
        let size = (1280, 1024);
        let version = (6, 42);
        let first = picture(size);
        let second = picture(size);
        let _guard = KEEP_GATE.lock().unwrap_or_else(|err| err.into_inner());
        assert!(keep_locked(&older, version, size, &first, Some(older_id)));
        assert!(recall(&older, version, size, older_id).is_some());
        assert!(keep_locked(&newer, version, size, &second, Some(newer_id)));
        assert!(recall(&older, version, size, older_id).is_none());
        let recalled = recall(&newer, version, size, newer_id).unwrap();
        assert!(Arc::ptr_eq(&recalled, &second));
        let kept = KEPT.lock().unwrap();
        assert!(kept.iter().map(|entry| bytes(&entry.3)).sum::<usize>() <= KEPT_BYTES);
    }

    #[test]
    fn perf_list_grid_reuse_rejects_over_eight_mib() {
        let root = crate::preview_quality::tests::Root::new();
        let (path, identity) = source(&root, "oversized.jpg");
        let size = (2048, 1025);
        let version = (6, 42);
        let picture = picture(size);
        let _guard = KEEP_GATE.lock().unwrap_or_else(|err| err.into_inner());
        assert!(keep_locked(&path, version, size, &picture, Some(identity)));
        assert!(recall(&path, version, size, identity).is_none());
    }
}
