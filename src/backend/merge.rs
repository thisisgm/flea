// Folder merge: everything missing copied or moved in, files that exist in both asked about once.
use crate::backend::collide::{MenuCapture, Place, Policy, Question, SHOWN};
use crate::backend::undo::ItemIdentity;
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[path = "merge_walk.rs"]
mod walk;
#[cfg(test)]
pub use walk::walk;
use walk::walk_with_snap;

// One file-level collision the walk found: the source entry and the destination name it would take.
pub struct Found {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub rel: String,
    pub dir: bool,
    pub mode: u32,
    pub(crate) identity: Option<ItemIdentity>,
}

// A link is copied as the link, so only a real directory on both sides merges without a question.
pub(crate) fn real_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
}

// The transfer loop's own test for a folder pair, beside the question that listed it.
pub(crate) fn is_mergeable(src: &Path, dst: &Path) -> bool {
    real_dir(src) && real_dir(dst)
}

// A menu question's sources as paths, so a merge walk reuses the capture instead of a live selection the dialog already expired.
pub(crate) fn menu_paths(question: &Question) -> Option<Vec<String>> {
    question.menu.as_ref().map(|menu| {
        menu.items
            .iter()
            .map(|item| item.path.exact_text().to_string())
            .collect()
    })
}

// Entries a copied tree holds, itself included, so the status counts what landed: from/trip with a.txt and sub/b.txt is 4.
pub(crate) fn count_tree(path: &Path) -> usize {
    // A symlink lands as the link itself: count one and never walk its target.
    if path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) {
        return 1;
    }
    let mut count = 1;
    let Ok(entries) = std::fs::read_dir(path) else { return count };
    for entry in entries.flatten() {
        // d_type answers dir-ness for free; a symlink is never a dir here, so none is descended into.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            count += count_tree(&entry.path());
        } else {
            count += 1;
        }
    }
    count
}

// The walk's collisions joined onto the outer question, so one transfer answers both cards.
pub fn combine(mut question: Question, inner: Vec<Found>) -> Question {
    for found in &inner {
        if let Some(there) = &found.identity {
            question.seen.insert(found.src.clone(), there.clone());
        } else if let Ok(there) = ItemIdentity::inspect(&found.dst) {
            question.seen.insert(found.src.clone(), there);
        }
    }
    question
}

// How many inner entries one merged folder landed, kept both, skipped or failed.
#[derive(Default)]
pub struct Counts {
    pub merged: usize,
    pub kept_both: usize,
    pub skipped: usize,
    pub failed: Vec<String>,
    pub cancelled: bool,
}

// How many failures the item error names before it counts the rest.
const REPORTED_FAILURES: usize = 3;

impl Counts {
    // Keeps a cancellation stop flag and any non-plain cancellation recovery warning separate from
    // the capped sibling failure summary so cancelling a later child never drops earlier failures,
    // their retry, or recovery diagnostics while isolated cancel stays unchanged.
    pub(crate) fn finish_merge(
        &mut self,
        before: usize,
        dst_dir: &Path,
        walked: Result<(), crate::error::FleaError>,
        cancelled_flag: bool,
    ) -> Result<(), crate::error::FleaError> {
        let mut recovery = None;
        if let Err(e) = walked {
            if crate::backend::collide::cancelled(&e.msg) {
                self.cancelled = true;
                if self.failed[before..].is_empty() {
                    return Err(e);
                }
                if e.msg != crate::backend::collide::CANCELLED {
                    recovery = Some(e.msg);
                }
            } else {
                if cancelled_flag {
                    self.cancelled = true;
                }
                return Err(e);
            }
        }
        let own = &self.failed[before..];
        if own.is_empty() {
            Ok(())
        } else {
            let shown = own.iter().take(REPORTED_FAILURES).cloned().collect::<Vec<_>>().join("; ");
            let mut msg = if own.len() > REPORTED_FAILURES {
                format!("{shown}; and {} more", own.len() - REPORTED_FAILURES)
            } else {
                shown
            };
            if let Some(warning) = recovery {
                msg.push_str("; ");
                msg.push_str(&warning);
            }
            Err(crate::error::FleaError {
                where_: "transfer".into(),
                path: dst_dir.to_string_lossy().to_string(),
                msg,
            })
        }
    }
}

// Sample output: {"t":"mergecollisions","id":8,"total":2,"names":[{"n":"IMG_4120.HEIC","d":false,"i":"image-x-generic"}]}
pub fn mergecollisions_line(id: usize, total: usize, names: &str) -> String {
    format!(r#"{{"t":"mergecollisions","id":{},"total":{},"names":[{}]}}"#, id, total, names)
}

fn names_line(found: &[Found], mime: &crate::backend::mime::Db, icons: &crate::backend::icons::Names) -> String {
    found.iter().take(SHOWN).map(|s| format!(r#"{{"n":"{}","d":{},"i":"{}"}}"#,
        escape(&s.rel), s.dir, escape(icons.icon_for(mime.lookup(&s.rel), s.dir, s.mode)))).collect::<Vec<_>>().join(",")
}

// Read-only beside the loop, like collisions; the latest question asked is the one kept.
pub(crate) fn ask_beside(
    ops: &mut crate::backend::opsdispatch::Ops,
    id: usize,
    menu_id: usize,
    named: Vec<String>,
    dest: &str,
    mime: &std::sync::Arc<crate::backend::mime::Db>,
    icons: &std::sync::Arc<crate::backend::icons::Names>,
) {
    // The first card's capture is the source list: its dialog already expired the live one.
    let outer = ops
        .question
        .as_ref()
        .filter(|q| q.dest == *flea::bytename::view(dest));
    let paths = match (outer.and_then(menu_paths), menu_id) {
        (Some(captured), _) => captured,
        (None, 0) => named,
        (None, _) => Vec::new(),
    };
    let base = walk_base(outer);
    let fat = outer.and_then(|q| q.fat);
    ops.asked += 1;
    let snap = crate::backend::iomount::mount_snapshot().ok();
    let (turn, tx, dest, mime, icons) = (ops.asked, ops.tx.clone(), dest.to_string(), std::sync::Arc::clone(mime), std::sync::Arc::clone(icons));
    std::thread::spawn(move || {
        let inner = walk_with_snap(&paths, &flea::bytename::view(&dest), fat, snap);
        let total = inner.len();
        let names = names_line(&inner, &mime, &icons);
        let mut question = Question { id, dest: flea::bytename::exact(&dest), seen: HashMap::new(), twins: Default::default(), menu: None, fat };
        if let Some((dest, seen, twins, menu)) = base {
            question.dest = dest;
            question.seen = seen;
            question.twins = twins;
            question.menu = menu;
            question = combine(question, inner);
        }
        let line = mergecollisions_line(id, total, &names);
        let _ = tx.send(crate::backend::opsreq::OpMsg::Asked { turn, question, line });
    });
}

// The first card's destination, seen names, twins and menu capture, which the merge card's question carries on.
pub(crate) type WalkBase = (PathBuf, HashMap<PathBuf, ItemIdentity>, HashSet<PathBuf>, Option<MenuCapture>);

// The walk's inputs packaged for its thread, so the question arm keeps one call.
pub(crate) fn walk_base(outer: Option<&Question>) -> Option<WalkBase> {
    outer.map(|q| (q.dest.clone(), q.seen.clone(), q.twins.clone(), q.menu.clone()))
}

// A merge choice that reaches placement lands without replacing: the fold answers folder pairs before this runs.
pub(crate) fn land_unmerged(dst: PathBuf) -> Place {
    Place::Land { to: dst, replace: false }
}

// A keep-both landing names a file the request did not name.
pub(crate) fn kept_name(dst: &Path, name: &str) -> bool {
    dst.file_name().map(|n| n.exact_text()).as_deref() != Some(name)
}

// A merge entry that is not a folder pair takes the second card's answer through the same land below.
pub(crate) fn merge_place(policy: &Policy, src: &Path, dst: PathBuf, moving: bool, table: &super::collide::Table, dir_remote: bool) -> Place {
    policy.inner().place_in(src, dst, false, moving, table, dir_remote)
}

// One merging folder names itself, several name the destination they folded into.
pub(crate) fn merge_into_name(merged: &[String], dest: &Path) -> String {
    match merged {
        [one] => one.clone(),
        _ => {
            let dest = crate::backend::opsreq::destdir::spelled(dest);
            dest.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty())
                .unwrap_or_else(|| dest.to_string_lossy().into_owned())
        }
    }
}

// Sample output: {"t":"transferdone","id":12,"ok":1,"failed":0,"skipped":0,"cancelled":false,"retryPaths":[],"durable":false,"note":"","merged":212,"keptBoth":3,"into":"trip"}
pub(crate) fn transferdone_merge_line(msg: &super::opsreq::OpMsg) -> String {
    let super::opsreq::OpMsg::MergeDone {
        id,
        ok,
        failed,
        skipped,
        cancelled,
        retry,
        durable,
        note,
        merged,
        kept_both,
        into,
        refused,
        ..
    } = msg
    else {
        return String::new();
    };
    let paths: Vec<_> = retry
        .iter()
        .map(|(path, _)| format!("\"{}\"", escape(&path.exact_text())))
        .collect();
    format!(
        r#"{{"t":"transferdone","id":{},"ok":{},"failed":{},"skipped":{},"cancelled":{},"retryPaths":[{}],"durable":{},"note":"{}","merged":{},"keptBoth":{},"into":"{}"{}}}"#,
        id,
        ok,
        failed,
        skipped,
        cancelled,
        paths.join(","),
        durable,
        escape(note),
        merged,
        kept_both,
        escape(into),
        super::opsreq::refused_field(refused)
    )
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
