// Rebases on-disk copy-list manifests with 1-FD openat streaming, fstat revalidation, and replay-position state.
use super::super::{guard, lists_in, FOLDERS};
use super::{decode_name, identity, put_identity, word, ID_BYTES, MAGIC, WORD};
use crate::backend::manifestdir::current_uid;
use crate::backend::opsreq::destdir::spelled;
use crate::backend::trashmanifest::Manifest;
use crate::backend::undo::{ItemIdentity, Step};
use crate::backend::undorebase::{follows_final_symlink, split_path, RebaseMap, ScanOutcome};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};

#[path = "undolistscan.rs"]
mod scan;
use scan::{open_list_unlocked, openat_list_checked};
pub(crate) use scan::{
    open_lists_dir, scan_known_lists, scan_known_lists_in, scan_list_at, scan_list_for_capture,
};

// Explicit outcome of updating a pending copy-list manifest so write/reopen/decode failures never vanish.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListUpdate {
    NoOp,
    Updated,
}

fn write_slot(manifest: &Manifest, body: u64, offset: usize, now: &ItemIdentity) -> io::Result<()> {
    let mut out = Vec::with_capacity(ID_BYTES);
    put_identity(&mut out, now);
    manifest.file().write_all_at(&out, body + offset as u64)
}

const WORK_CHANGES: u8 = 1 << 0;
const WORK_RECREATED: u8 = 1 << 1;
const WORK_EXPIRE_ACTIVE: u8 = 1 << 2;
const WORK_EXPIRE_LINKS: u8 = 1 << 3;
const WORK_COPY_LINKS: u8 = 1 << 4;

fn manifest_plan(
    dest: Option<&Path>,
    map: &RebaseMap,
    allow_recreated: bool,
) -> Option<(Option<PathBuf>, u8)> {
    let resolved_dest = dest.map(|dir| map.resolve_dir(dir).into_owned());
    let mut flags = 0u8;
    if map.has_changes() {
        flags |= WORK_CHANGES;
    }
    if allow_recreated && map.has_live_recreated() {
        flags |= WORK_RECREATED;
    }
    if allow_recreated
        && resolved_dest
            .as_deref()
            .is_some_and(|dir| map.has_active_under(dir))
    {
        flags |= WORK_EXPIRE_ACTIVE;
    }
    if allow_recreated
        && resolved_dest
            .as_deref()
            .is_some_and(|dir| map.has_links_in_dir(dir))
    {
        flags |= WORK_EXPIRE_LINKS;
    }
    if allow_recreated && resolved_dest.is_some() && map.has_links() {
        flags |= WORK_COPY_LINKS;
    }
    (flags != 0).then_some((resolved_dest, flags))
}

// Rewrites matching source/created slots in one list, failing on any read, decode, count, or write error.
fn rebase_manifest(
    manifest: &Manifest,
    dest: Option<&Path>,
    map: &mut RebaseMap,
    allow_recreated: bool,
) -> Result<ListUpdate, ()> {
    let Some((resolved_dest, flags)) = manifest_plan(dest, map, allow_recreated) else {
        return Ok(ListUpdate::NoOp);
    };
    rebase_manifest_with_plan(manifest, resolved_dest, flags, map, allow_recreated)
}

fn rebase_manifest_with_plan(
    manifest: &Manifest,
    resolved_dest: Option<PathBuf>,
    flags: u8,
    map: &mut RebaseMap,
    allow_recreated: bool,
) -> Result<ListUpdate, ()> {
    let need_changes = flags & WORK_CHANGES != 0;
    let need_recreated = flags & WORK_RECREATED != 0;
    let expire_dest_active = flags & WORK_EXPIRE_ACTIVE != 0;
    let expire_dest_links = flags & WORK_EXPIRE_LINKS != 0;
    let copy_dest_links = flags & WORK_COPY_LINKS != 0;
    let (mut reader, mut at) = (manifest.records().reader(), 0);
    let Ok(Some(head)) = reader.next(&mut at) else {
        return Err(());
    };
    if !head.starts_with(MAGIC) || head.len() < 2 * WORD {
        return Err(());
    }
    let Some(declared_count) = word(&head, 1) else {
        return Err(());
    };
    let base = Path::new(OsStr::from_bytes(&head[2 * WORD..]));
    let resolved_base =
        (need_recreated || copy_dest_links).then(|| map.resolve_dir(base).into_owned());
    let mut body = at + WORD as u64;
    let mut decoded_count = 0u64;
    loop {
        let bytes = match reader.next(&mut at) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => return Err(()),
        };
        decoded_count = decoded_count.checked_add(1).ok_or(())?;
        let was_src = bytes.get(..ID_BYTES).and_then(identity).ok_or(())?;
        let was_dst = bytes
            .get(ID_BYTES..2 * ID_BYTES)
            .and_then(identity)
            .ok_or(())?;
        let (name, from) = decode_name(&bytes).ok_or(())?;
        let src_is_sym = was_src.is_symlink();
        let hit = if allow_recreated {
            map.names_live_redo(was_src.parts())
        } else {
            map.names_undo(was_src.parts())
        };
        if hit {
            let mut now = was_src.clone();
            if allow_recreated {
                if let Some(base_dir) = resolved_base.as_deref() {
                    if from.is_empty() {
                        map.redo_moved_at_resolved(base_dir, name, &mut now);
                    } else {
                        let from_path = Path::new(OsStr::from_bytes(from));
                        if follows_final_symlink(from_path) {
                            map.redo_moved_at(Some(from_path), &mut now);
                        } else {
                            let (dir, leaf) = split_path(from_path);
                            map.redo_moved_at_parts(Some((dir, leaf)), &mut now);
                        }
                    }
                } else {
                    map.moved(&mut now);
                }
            } else {
                map.moved(&mut now);
            }
            if now != was_src {
                write_slot(manifest, body, 0, &now).map_err(|_| ())?;
            }
        }
        if need_changes && map.names_undo(was_dst.parts()) {
            let mut now = was_dst.clone();
            map.moved(&mut now);
            if now != was_dst {
                write_slot(manifest, body, ID_BYTES, &now).map_err(|_| ())?;
            }
        }
        if let Some(dir) = resolved_dest.as_deref() {
            if copy_dest_links && src_is_sym {
                if let Some(base_dir) = resolved_base.as_deref() {
                    map.copy_link_in_list(base_dir, from, dir, name);
                }
            } else if expire_dest_active || expire_dest_links {
                map.expire_in_dir_resolved(dir, name);
            }
        }
        body = at + WORD as u64;
    }
    if decoded_count != declared_count {
        return Err(());
    }
    Ok(ListUpdate::Updated)
}

// Rebases one pending redo Step::Copied list at its own replay position, opening 1 fd via openat + fstat under lock.
pub(crate) fn rebase_list_step(step: &Step, map: &mut RebaseMap) -> Result<ListUpdate, ()> {
    let Step::Copied {
        from,
        to,
        source,
        manifest_nonce: Some(nonce),
        ..
    } = step
    else {
        return Ok(ListUpdate::NoOp);
    };
    let allow_recreated = map.has_recreated();
    let Some((resolved_dest, flags)) = manifest_plan(Some(to.as_path()), map, allow_recreated)
    else {
        return Ok(ListUpdate::NoOp);
    };
    let manifest = if let Some(stream) = map.list_stream() {
        let dir_fd = stream.dir_fd.as_deref().ok_or(())?;
        let norm_from = spelled(from);
        if norm_from.parent() != Some(spelled(&stream.dir_path).as_ref()) {
            return Err(());
        }
        let file_name = norm_from.file_name().and_then(OsStr::to_str).ok_or(())?;
        let expected = if allow_recreated {
            stream.pending_meta.get(file_name).copied()
        } else {
            stream
                .pending_meta
                .get(file_name)
                .copied()
                .or_else(|| stream.known_meta.get(file_name).map(|(_, meta)| *meta))
        }
        .ok_or(())?;
        openat_list_checked(dir_fd.as_raw_fd(), file_name, expected).ok_or(())?
    } else {
        open_list_unlocked(from).map_err(|_| ())?
    };
    let meta = manifest.file().metadata().map_err(|_| ())?;
    if !meta.is_file()
        || meta.uid() != current_uid()
        || ItemIdentity::record(&meta).parts() != source.parts()
        || source.to_parts().3 != meta.len()
        || meta.len() != manifest.len()
    {
        return Err(());
    }
    let outcome = rebase_manifest_with_plan(&manifest, resolved_dest, flags, map, allow_recreated)?;
    if outcome == ListUpdate::Updated {
        map.mark_list_rebased(*nonce);
    }
    Ok(outcome)
}

fn rebase_move_only(manifest: &Manifest, map: &RebaseMap) {
    let (mut reader, mut at) = (manifest.records().reader(), 0);
    let Ok(Some(head)) = reader.next(&mut at) else {
        return;
    };
    if !head.starts_with(MAGIC) || head.len() < 2 * WORD {
        return;
    }
    let mut body = at + WORD as u64;
    while let Ok(Some(bytes)) = reader.next(&mut at) {
        for offset in [0, ID_BYTES] {
            if let Some(was) = bytes.get(offset..offset + ID_BYTES).and_then(identity)
                && map.names_undo(was.parts())
            {
                let mut now = was.clone();
                map.moved(&mut now);
                if now != was {
                    let _ = write_slot(manifest, body, offset, &now);
                }
            }
        }
        body = at + WORD as u64;
    }
}

// Applies move-only changes to every list not already rebased during a redo walk, streaming 1 fd at a time via openat.
pub(crate) fn moved_except(map: &RebaseMap) {
    if !map.has_changes() {
        return;
    }
    if let Some(stream) = map.list_stream() {
        let Some(dir_fd) = stream.dir_fd.as_deref() else {
            return;
        };
        for (file_name, &(nonce, expected)) in &stream.known_meta {
            if map.is_list_rebased(nonce) || map.is_list_failed(nonce) {
                continue;
            }
            let Some(manifest) = openat_list_checked(dir_fd.as_raw_fd(), file_name, expected)
            else {
                continue;
            };
            rebase_move_only(&manifest, map);
        }
        return;
    }
    let folders = guard(&FOLDERS).clone();
    let lists: Vec<_> = folders
        .iter()
        .flat_map(|folder| lists_in(folder, false))
        .collect();
    for (nonce, path) in lists {
        if map.is_list_rebased(nonce) || map.is_list_failed(nonce) {
            continue;
        }
        let Ok(manifest) = open_list_unlocked(&path) else {
            continue;
        };
        rebase_move_only(&manifest, map);
    }
}

// Items a move, an undo or a redo gave a new identity: every list that names one is told, as the history's own steps are.
pub(crate) fn moved<'a>(pairs: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>) {
    moved_split(pairs, std::iter::empty());
}

// Recreated items rebase only a list's source slot at the matching source path so a recycled inode never rewrites other paths or created slots.
pub(crate) fn moved_split<'a>(
    changes: impl IntoIterator<Item = (&'a ItemIdentity, &'a ItemIdentity)>,
    recreated: impl IntoIterator<Item = (&'a Path, &'a ItemIdentity, &'a ItemIdentity)>,
) {
    let changes: Vec<_> = changes.into_iter().collect();
    let recreated: Vec<_> = recreated.into_iter().collect();
    if changes.is_empty() && recreated.is_empty() {
        return;
    }
    let folders = guard(&FOLDERS).clone();
    let lists: Vec<_> = folders
        .iter()
        .flat_map(|folder| lists_in(folder, false))
        .collect();
    if lists.is_empty() {
        return;
    }
    let mut disk = crate::backend::undorebase::DiskLinks::default();
    if !recreated.is_empty() {
        let mut dirs: HashSet<PathBuf> = recreated
            .iter()
            .filter_map(|(p, _, _)| p.parent().map(Path::to_path_buf))
            .collect();
        for (_, path) in &lists {
            if let ScanOutcome::Complete(summary) = scan_list_for_capture(path, None, |_| false) {
                if summary.base.is_absolute() {
                    dirs.insert(summary.base);
                }
                dirs.extend(summary.explicit_dirs);
            }
        }
        disk.probe_dirs(dirs);
    }
    let mut map = RebaseMap::split_with_links(changes, recreated, disk);
    let allow_recreated = map.has_recreated();
    for manifest in lists
        .iter()
        .filter_map(|(_, path)| open_list_unlocked(path).ok())
    {
        let _ = rebase_manifest(&manifest, None, &mut map, allow_recreated);
    }
}
