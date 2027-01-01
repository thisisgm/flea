// Lock-free 1-FD copy-list directory opening, openat/fstat scanning, and metadata revalidation.
use super::super::super::{FOLDER, REGULAR};
use super::super::{decode_name, identity, open_list, word, ID_BYTES, MAGIC, WORD};
use crate::backend::manifestdir::current_uid;
use crate::backend::trashmanifest::Manifest;
use crate::backend::undo::ItemIdentity;
use crate::backend::undorebase::{
    split_path, ExpectedListMeta, ListCapture, ListStream, ScanOutcome,
};
use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr};
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) fn open_list_unlocked(path: &Path) -> io::Result<Manifest> {
    #[cfg(test)]
    assert!(
        !crate::backend::undoshare::lock_is_held(),
        "list rebase must never call open_list under undosharelock ({})",
        path.display()
    );
    open_list(path)
}

// Opens at most one verified directory descriptor for undo-lists strictly outside undosharelock.
pub(crate) fn open_lists_dir(folder: &Path) -> Option<Arc<File>> {
    #[cfg(test)]
    {
        let held = crate::backend::undoshare::lock_is_held();
        crate::backend::undoprobe::list_lstat(held);
        assert!(
            !held,
            "open_lists_dir must never run under undosharelock ({})",
            folder.display()
        );
    }
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_DIRECTORY | crate::oflags::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(folder)
        .ok()?;
    let meta = dir.metadata().ok()?;
    if !meta.is_dir() || meta.uid() != current_uid() || meta.mode() & 0o077 != 0 {
        return None;
    }
    Some(Arc::new(dir))
}

fn openat_list(
    dir_fd: RawFd,
    file_name: &str,
    writable: bool,
) -> io::Result<(Manifest, ExpectedListMeta)> {
    if file_name.is_empty()
        || file_name == "."
        || file_name == ".."
        || file_name.contains('/')
        || file_name.contains('\0')
    {
        return Err(ErrorKind::InvalidInput.into());
    }
    let cname = CString::new(file_name).map_err(|_| io::Error::from(ErrorKind::InvalidInput))?;
    let access = if writable {
        libc::O_RDWR
    } else {
        libc::O_RDONLY
    };
    let flags = access | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    // SAFETY: dir_fd is a live open directory descriptor and cname is a valid NUL-terminated string.
    let fd = unsafe { libc::openat(dir_fd, cname.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat returned a new owned non-negative file descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != current_uid() {
        return Err(ErrorKind::InvalidData.into());
    }
    let expected = ExpectedListMeta {
        dev: meta.dev(),
        ino: meta.ino(),
        uid: meta.uid(),
        len: meta.len(),
    };
    Ok((Manifest::over(file, expected.len), expected))
}

pub(super) fn openat_list_checked(
    dir_fd: RawFd,
    file_name: &str,
    expected: ExpectedListMeta,
) -> Option<Manifest> {
    let (manifest, actual) = openat_list(dir_fd, file_name, true).ok()?;
    (actual == expected).then_some(manifest)
}

fn list_names_in(folder: &Path) -> Vec<(u64, String)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let leaf = entry.file_name();
            let name = leaf.to_str()?;
            Some((u64::from_str_radix(name, 16).ok()?, name.to_owned()))
        })
        .collect()
}

// Scans known move-only lists one file at a time via openat + fstat, recording metadata without holding list fds.
pub(crate) fn scan_known_lists_in(
    dir_path: &Path,
    dir_fd: &File,
    known: &mut HashMap<String, (u64, ExpectedListMeta)>,
    reuse: impl Fn(&str) -> Option<ExpectedListMeta>,
) {
    for (nonce, name) in list_names_in(dir_path) {
        if known.contains_key(&name) {
            continue;
        }
        if let Some(meta) = reuse(&name) {
            known.insert(name, (nonce, meta));
            continue;
        }
        if let Ok((manifest, meta)) = openat_list(dir_fd.as_raw_fd(), &name, false) {
            drop(manifest);
            known.insert(name, (nonce, meta));
        }
    }
}

pub(crate) fn scan_known_lists(shared_dir: &Path, lists_dir: Option<Arc<File>>) -> ListStream {
    let dir_path = shared_dir.join(FOLDER);
    let dir_fd = lists_dir.or_else(|| open_lists_dir(&dir_path));
    let mut known_meta = HashMap::new();
    if let Some(fd) = dir_fd.as_deref() {
        scan_known_lists_in(&dir_path, fd, &mut known_meta, |_| None);
    }
    ListStream {
        dir_path,
        dir_fd,
        pending_meta: HashMap::new(),
        known_meta,
    }
}

fn scan_manifest(
    manifest: &Manifest,
    expected: ExpectedListMeta,
    recorded: Option<&ItemIdentity>,
    want_hardlink: impl Fn(&ItemIdentity) -> bool,
) -> ScanOutcome {
    if let Some(src) = recorded
        && (src.parts() != (expected.dev, expected.ino, REGULAR)
            || src.to_parts().3 != expected.len)
    {
        return ScanOutcome::Incomplete;
    }
    let mut out = ListCapture::default();
    let (mut reader, mut at) = (manifest.records().reader(), 0);
    let Ok(Some(head)) = reader.next(&mut at) else {
        return ScanOutcome::Incomplete;
    };
    if !head.starts_with(MAGIC) || head.len() < 2 * WORD {
        return ScanOutcome::Incomplete;
    }
    let Some(declared_count) = word(&head, 1) else {
        return ScanOutcome::Incomplete;
    };
    let base = Path::new(OsStr::from_bytes(&head[2 * WORD..]));
    if base.is_absolute() {
        out.base = base.to_path_buf();
    }
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut last_explicit: Option<PathBuf> = None;
    let mut decoded_count = 0u64;
    loop {
        let bytes = match reader.next(&mut at) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => return ScanOutcome::Incomplete,
        };
        let Some(next_count) = decoded_count.checked_add(1) else {
            return ScanOutcome::Incomplete;
        };
        decoded_count = next_count;
        let Some(was) = bytes.get(..ID_BYTES).and_then(identity) else {
            return ScanOutcome::Incomplete;
        };
        if bytes
            .get(ID_BYTES..2 * ID_BYTES)
            .and_then(identity)
            .is_none()
        {
            return ScanOutcome::Incomplete;
        }
        let Some((name, from)) = decode_name(&bytes) else {
            return ScanOutcome::Incomplete;
        };
        let is_sym = was.is_symlink();
        let is_hl = want_hardlink(&was);
        let explicit = if from.is_empty() {
            None
        } else {
            let p = Path::new(OsStr::from_bytes(from));
            let (dir, _) = split_path(p);
            if dir.is_absolute() && last_explicit.as_deref() != Some(dir) {
                let owned = dir.to_path_buf();
                if seen_dirs.insert(owned.clone()) {
                    out.explicit_dirs.push(owned.clone());
                }
                last_explicit = Some(owned);
            }
            Some(p.to_path_buf())
        };
        if is_sym {
            out.symlinks.push((explicit.clone(), name.to_os_string()));
        }
        if is_hl {
            out.hardlink_sources
                .push((explicit, name.to_os_string(), was));
        }
    }
    if decoded_count != declared_count {
        return ScanOutcome::Incomplete;
    }
    out.expected = Some(expected);
    ScanOutcome::Complete(out)
}

// Scans one list via openat(lists_dir_fd) strictly outside undosharelock and closes its fd before returning.
pub(crate) fn scan_list_at(
    dir_fd: &File,
    file_name: &str,
    recorded: Option<&ItemIdentity>,
    want_hardlink: impl Fn(&ItemIdentity) -> bool,
) -> ScanOutcome {
    #[cfg(test)]
    assert!(
        !crate::backend::undoshare::lock_is_held(),
        "scan_list_at must never run under undosharelock ({file_name})"
    );
    let Ok((manifest, expected)) = openat_list(dir_fd.as_raw_fd(), file_name, false) else {
        return ScanOutcome::Incomplete;
    };
    scan_manifest(&manifest, expected, recorded, want_hardlink)
}

// Scans a copy-list manifest strictly outside undosharelock and closes its fd before returning.
pub(crate) fn scan_list_for_capture(
    path: &Path,
    recorded: Option<&ItemIdentity>,
    want_hardlink: impl Fn(&ItemIdentity) -> bool,
) -> ScanOutcome {
    let Ok(manifest) = open_list_unlocked(path) else {
        return ScanOutcome::Incomplete;
    };
    let Ok(meta) = manifest.file().metadata() else {
        return ScanOutcome::Incomplete;
    };
    let expected = ExpectedListMeta {
        dev: meta.dev(),
        ino: meta.ino(),
        uid: meta.uid(),
        len: meta.len(),
    };
    scan_manifest(&manifest, expected, recorded, want_hardlink)
}

#[cfg(test)]
mod tests {
    use super::super::super::{COUNT_AT, FRAMING};
    use super::*;
    use crate::backend::testdir::TestDir;
    use crate::backend::undo::{copied_as, ItemIdentity};
    use std::os::unix::fs::FileExt;

    #[test]
    fn truncated_manifest_returns_incomplete_without_expected_meta() {
        let root = TestDir::new("undolistscan-trunc");
        let history = root.join("history");
        let src = root.dir("src");
        let dst = root.dir("dst");
        let f1 = root.file("src/a", "1");
        let f2 = root.file("src/b", "2");
        let id1 = ItemIdentity::inspect(&f1).unwrap();
        let id2 = ItemIdentity::inspect(&f2).unwrap();
        let mut open = super::super::super::Open::create(&history, &src).unwrap();
        let r1 = open.record(&copied_as(&f1, &dst.join("a"), id1.clone(), id1));
        let r2 = open.record(&copied_as(&f2, &dst.join("b"), id2.clone(), id2));
        let r2_len = r2.len();
        open.append(&[r1, r2]).unwrap();
        let path = open.path.clone();
        // Unfinalized header count (0 placeholder under 2 frames) must not pass as Complete.
        assert!(matches!(
            scan_list_for_capture(&path, None, |_| false),
            ScanOutcome::Incomplete
        ));
        open.manifest
            .file()
            .write_all_at(&2u64.to_le_bytes(), COUNT_AT)
            .unwrap();
        let recorded = ItemIdentity::record(&open.manifest.file().metadata().unwrap());
        drop(open);

        assert!(matches!(
            scan_list_for_capture(&path, Some(&recorded), |_| false),
            ScanOutcome::Complete(cap) if cap.expected.is_some()
        ));
        let wrong_len = ItemIdentity::from_parts(
            recorded.parts().0,
            recorded.parts().1,
            recorded.parts().2,
            recorded.to_parts().3 - 1,
            recorded.to_parts().4,
            recorded.to_parts().5,
            recorded.born(),
        );
        assert!(matches!(
            scan_list_for_capture(&path, Some(&wrong_len), |_| false),
            ScanOutcome::Incomplete
        ));
        let raw = std::fs::read(&path).unwrap();
        // Exact record-boundary truncation (1 complete frame under header count 2) must be Incomplete.
        std::fs::write(&path, &raw[..raw.len() - (FRAMING as usize + r2_len)]).unwrap();
        assert!(matches!(
            scan_list_for_capture(&path, None, |_| false),
            ScanOutcome::Incomplete
        ));
        // Mid-record truncation must also be Incomplete.
        std::fs::write(&path, &raw[..raw.len() - 10]).unwrap();
        assert!(matches!(
            scan_list_for_capture(&path, None, |_| false),
            ScanOutcome::Incomplete
        ));
    }
}
