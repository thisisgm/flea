// The collisions question a paste or a drop asks first, read-only, and the line the card draws it from.
use super::names::read_remote_names;
use super::{already_there_guarded, identity_in, Parents, Question, Table, SHOWN};
use crate::backend::{icons::Names, iomount::MountSnapshot, mime::Db, opsreq::usable_dest};
use crate::json::escape;
use flea::bytename::ExactText as _;
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// One colliding source as the card draws it: its name, the exact name it lands on, and the kind its mark is chosen from.
pub(super) struct Shown {
    pub(super) name: String,
    pub(super) exact: String,
    pub(super) dir: bool,
    pub(super) mode: u32,
}

struct Candidate {
    src: PathBuf,
    dst: PathBuf,
    leaf: String,
    utf8_unrenamed: bool,
    real_dir: bool,
    dir: bool,
    mode: u32,
}

#[cfg(test)]
pub(super) fn ask(
    id: usize,
    paths: &[String],
    dest: &str,
    fat: Option<crate::backend::fatnames::Choice>,
) -> (Question, Vec<Shown>) {
    let (q, s, _) = ask_with_mergeable(id, paths, dest, fat, None);
    (q, s)
}

// The question itself, read-only: collisions and mergeable in one pass, with a single remote folder scan when cheaper.
pub(super) fn ask_with_mergeable(
    id: usize,
    paths: &[String],
    dest: &str,
    fat: Option<crate::backend::fatnames::Choice>,
    snap: Option<Arc<MountSnapshot>>,
) -> (Question, Vec<Shown>, bool) {
    let mut question = Question {
        id,
        dest: flea::bytename::exact(dest),
        seen: HashMap::new(),
        twins: HashSet::new(),
        menu: None,
        fat,
    };
    let mut shown = Vec::new();
    // An unusable destination asks nothing: the transfer that follows answers its own error.
    let Ok(dest_path) = usable_dest(dest) else {
        return (question, shown, false);
    };
    let (table, Some(dest_real)) = Table::for_question(snap, &dest_path) else {
        return (question, shown, false);
    };
    let on_fat = crate::backend::fatnames::answered_on_fat(fat, &dest_path);
    let mut parents = Parents::default();
    let mut claimed = crate::backend::fatnames::casefold::Claimed::new(&dest_path);
    let mut mergeable = false;
    if !table.dest_remote() {
        for raw in paths {
            if let Some(c) =
                prepare(raw, &dest_path, &dest_real, (fat, on_fat), &mut parents, &table)
            {
                record_one(
                    &c,
                    identity_in(&c.dst, &table).ok(),
                    &mut claimed,
                    &mut question,
                    &mut shown,
                    &mut mergeable,
                );
            }
        }
        return (question, shown, mergeable);
    }
    let candidates: Vec<_> = paths
        .iter()
        .filter_map(|raw| {
            prepare(raw, &dest_path, &dest_real, (fat, on_fat), &mut parents, &table)
        })
        .collect();
    if candidates.is_empty() {
        return (question, shown, false);
    }
    let Ok(index) = read_remote_names(&dest_real, None, candidates.len(), &table) else {
        return (question, shown, false);
    };
    for c in &candidates {
        let leaf_view = flea::bytename::view(&c.leaf);
        let check = index
            .as_ref()
            .is_none_or(|idx| idx.may_contain(leaf_view.as_os_str(), &c.dst, &table));
        let there = if check {
            match identity_in(&c.dst, &table) {
                Ok(there) => Some(there),
                Err(_) if table.is_stuck(&dest_path) => {
                    question.seen.clear();
                    question.twins.clear();
                    shown.clear();
                    return (question, shown, false);
                }
                Err(_) => None,
            }
        } else {
            None
        };
        record_one(c, there, &mut claimed, &mut question, &mut shown, &mut mergeable);
    }
    (question, shown, mergeable)
}

fn prepare(
    raw: &str,
    dest_path: &Path,
    dest_real: &Path,
    (fat, on_fat): (Option<crate::backend::fatnames::Choice>, bool),
    parents: &mut Parents,
    table: &Table,
) -> Option<Candidate> {
    let src = flea::bytename::view(raw);
    let src = &*src;
    let file_name = src.is_absolute().then(|| src.file_name()).flatten()?;
    let utf8_name = file_name.to_str().is_some();
    let name = file_name.exact_text().into_owned();
    let src_remote = src.parent().is_some_and(|p| parents.is_remote(p, table));
    let meta = table.symlink_metadata_under(src, src_remote).ok()?;
    let (dst, leaf) = crate::backend::fatnames::ask_leaf(fat, on_fat, dest_path, &name)?;
    // Same-folder items never ask: a copy keeps both and a move stays put, see Policy::place.
    if already_there_guarded(src, &leaf, &dst, dest_real, parents, table) {
        return None;
    }
    Some(Candidate {
        src: src.to_path_buf(),
        dst,
        utf8_unrenamed: utf8_name && leaf == name,
        leaf,
        real_dir: meta.is_dir() && !meta.file_type().is_symlink(),
        dir: meta.is_dir(),
        mode: meta.mode(),
    })
}

fn record_one(
    c: &Candidate,
    there: Option<crate::backend::undo::ItemIdentity>,
    claimed: &mut crate::backend::fatnames::casefold::Claimed,
    question: &mut Question,
    shown: &mut Vec<Shown>,
    mergeable: &mut bool,
) {
    let twin = claimed.taken(&c.leaf);
    let fresh = match there {
        Some(there) => {
            if !*mergeable && c.utf8_unrenamed && c.real_dir && there.is_dir() {
                *mergeable = true;
            }
            question.seen.insert(c.src.clone(), there).is_none()
        }
        None if twin => question.twins.insert(c.src.clone()),
        None => return,
    };
    if fresh && shown.len() < SHOWN {
        shown.push(Shown {
            name: flea::bytename::display(&c.leaf).into_owned(),
            exact: c.leaf.clone(),
            dir: c.dir,
            mode: c.mode,
        });
    }
}

// Sample output: {"t":"collisions","id":7,"total":1,"names":[{"n":"a.png","d":false,"i":"image-x-generic"}],"mergeable":false}
// A name that is not UTF-8 also carries its exact text in "x", so a client finds and locates that file and not its lossy twin.
pub(super) fn collisions_line(id: usize, total: usize, shown: &[Shown], mergeable: bool, mime: &Db, icons: &Names) -> String {
    let names: Vec<String> = shown.iter().map(|s| format!(r#"{{"n":"{}","d":{},"i":"{}"{}}}"#,
        escape(&s.name), s.dir, escape(icons.icon_for(mime.lookup(&s.name), s.dir, s.mode)),
        if s.exact == s.name { String::new() } else { format!(r#","x":"{}""#, escape(&s.exact)) })).collect();
    format!(r#"{{"t":"collisions","id":{},"total":{},"names":[{}],"mergeable":{}}}"#, id, total, names.join(","), mergeable)
}
