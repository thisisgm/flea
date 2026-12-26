// Recursive folder-merge collision walk, reusing one remote folder read per merging directory.
use super::Found;
use crate::backend::collide::{self, names, Parents, Table};
use crate::backend::fatnames::{self, Choice};
use crate::backend::iomount::MountSnapshot;
use crate::backend::undo::ItemIdentity;
use flea::bytename::ExactText as _;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

enum Top {
    Merge(PathBuf, PathBuf, Option<u64>),
    File(PathBuf, PathBuf, bool, u32, ItemIdentity),
}

struct WalkCtx<'a> {
    dest: &'a Path,
    single: bool,
    rename: bool,
    table: &'a Table,
}

// One walk of the sources against the destination, before anything is written; under Rename the names below a merging folder are the renamed ones.
#[cfg(test)]
pub fn walk(paths: &[String], dest: &Path, fat: Option<Choice>) -> Vec<Found> {
    walk_with_snap(paths, dest, fat, None)
}

pub(super) fn walk_with_snap(
    paths: &[String],
    dest: &Path,
    fat: Option<Choice>,
    snap: Option<Arc<MountSnapshot>>,
) -> Vec<Found> {
    let mut found = Vec::new();
    let Ok(dest_path) = crate::backend::opsreq::usable_dest(&dest.exact_text()) else {
        return found;
    };
    let (table, Some(dest_real)) = Table::for_question(snap, &dest_path) else {
        return found;
    };
    let rename = fatnames::renames(fat, fatnames::answered_on_fat(fat, &dest_path));
    let mut parents = Parents::default();
    let mut candidates = Vec::new();
    for raw in paths {
        let src = flea::bytename::view(raw);
        let src = &*src;
        if !src.is_absolute() {
            continue;
        }
        let Some(name) = src.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let src_remote = src.parent().is_some_and(|p| parents.is_remote(p, &table));
        let Ok(meta) = table.symlink_metadata_under(src, src_remote) else {
            continue;
        };
        let dst_top = dest_path.join(name);
        if collide::already_there_guarded(src, name, &dst_top, &dest_real, &mut parents, &table) {
            continue;
        }
        candidates.push((src.to_path_buf(), name.to_string(), dst_top, meta));
    }
    let top_index = if !table.dest_remote() {
        None
    } else {
        match names::read_remote_names(&dest_real, None, candidates.len(), &table) {
            Ok(index) => index,
            Err(()) => return found,
        }
    };
    let mut top = Vec::new();
    for (src, name, dst_top, meta) in candidates {
        if top_index
            .as_ref()
            .is_some_and(|idx| !idx.may_contain(OsStr::new(&name), &dst_top, &table))
        {
            continue;
        }
        let there = match collide::identity_in(&dst_top, &table) {
            Ok(there) => there,
            Err(_) if table.dest_remote() && table.is_stuck(&dest_path) => return found,
            Err(_) => continue,
        };
        if meta.is_dir() && !meta.file_type().is_symlink() && there.is_dir() {
            top.push(Top::Merge(src, dst_top, Some(there.len())));
        } else {
            top.push(Top::File(src, dst_top, meta.is_dir(), meta.mode(), there));
        }
    }
    // One merging folder shows its own relative names; several share the destination's.
    let single = top.iter().filter(|t| matches!(t, Top::Merge(..))).count() == 1;
    let ctx = WalkCtx {
        dest: &dest_path,
        single,
        rename,
        table: &table,
    };
    for item in top {
        match item {
            Top::Merge(src, dst_top, dst_size) => {
                walk_into(&src, &dst_top, dst_size, &ctx, &mut found);
            }
            Top::File(src, dst_top, dir, mode, there) => {
                found.push(Found {
                    src,
                    rel: rel_of(&dst_top, &dst_top, &dest_path, false),
                    dst: dst_top,
                    dir,
                    mode,
                    identity: Some(there),
                });
            }
        }
    }
    found
}

// Every name under a merging folder the destination already holds, except folders merging further down; rename says each lands as Rename names it.
fn walk_into(
    src_top: &Path,
    dst_top: &Path,
    dst_size: Option<u64>,
    ctx: &WalkCtx<'_>,
    found: &mut Vec<Found>,
) {
    let src_remote = ctx.table.for_dir(src_top);
    let dst_remote = ctx.table.for_dir(dst_top);
    let Some(entries) = names::read_src_entries(src_top, ctx.table) else {
        return;
    };
    if entries.is_empty() {
        return;
    }
    let dst_index = if !dst_remote {
        None
    } else {
        match names::read_remote_names(dst_top, dst_size, entries.len(), ctx.table) {
            Ok(index) => index,
            Err(()) => return,
        }
    };
    for (name, dir) in entries {
        let leaf = fatnames::inside_leaf(&name, ctx.rename);
        let dst_inner = dst_top.join(&leaf);
        if dst_index
            .as_ref()
            .is_some_and(|idx| !idx.may_contain(&leaf, &dst_inner, ctx.table))
        {
            continue;
        }
        let there = match collide::identity_under(&dst_inner, ctx.table, dst_remote) {
            Ok(there) => there,
            Err(_) if dst_remote && ctx.table.is_stuck(dst_top) => return,
            Err(_) => continue,
        };
        let src_inner = src_top.join(&name);
        if dir && there.is_dir() {
            walk_into(&src_inner, &dst_inner, Some(there.len()), ctx, found);
        } else if let Ok(meta) = ctx.table.symlink_metadata_under(&src_inner, src_remote) {
            found.push(Found {
                src: src_inner,
                rel: rel_of(&dst_inner, dst_top, ctx.dest, ctx.single),
                dst: dst_inner,
                dir: meta.is_dir(),
                mode: meta.mode(),
                identity: Some(there),
            });
        }
    }
}

// What the second card draws for one collision: its own folder's relative name, or the destination's when several merge.
fn rel_of(dst_inner: &Path, dst_top: &Path, dest: &Path, single: bool) -> String {
    let base = if single { dst_top } else { dest };
    dst_inner.strip_prefix(base).unwrap_or(dst_inner).to_string_lossy().to_string()
}
