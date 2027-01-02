// Multi-item Properties describes held identities and counts folders only under the menu's cancellation.
use super::menu_actions::{response, Selected, SELECTION_CHANGED};
use super::menucontents;
use super::opsreq::OpMsg;
use super::trashmanifest::Cancellation;
use crate::json::{escape, field_usize};
use flea::bytename::ExactText as _;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::sync::mpsc::Sender;

#[path = "menuproperties_remote.rs"]
mod remote;
#[path = "menuproperties_single.rs"]
mod single_item;
pub(super) use single_item::single;

#[derive(Clone, Copy)]
enum Kind { Folder, Link, Text, Image, Video, Audio, File, Special }

const KIND_NAMES: [(Kind, &str, &str, &str); 8] = [
    (Kind::Folder, "folder", "folder", "folders"),
    (Kind::Link, "link", "symbolic link", "symbolic links"),
    (Kind::Text, "text", "text", "texts"),
    (Kind::Image, "image", "image", "images"),
    (Kind::Video, "video", "video", "videos"),
    (Kind::Audio, "audio", "audio file", "audio files"),
    (Kind::File, "file", "file", "files"),
    (Kind::Special, "special", "special file", "special files"),
];

#[derive(Clone, Default)]
struct Summary {
    kinds: String,
    counts: [usize; KIND_NAMES.len()],
    parent: String,
    bytes: u64,
    newest: String,
    oldest: String,
    newest_epoch: Option<i64>,
    oldest_epoch: Option<i64>,
    partial: bool,
}

fn shared_parent(items: &[Selected]) -> String {
    let Some(first) = items.first().and_then(|item| item.path.parent()) else {
        return String::new();
    };
    if items.iter().all(|item| item.path.parent() == Some(first)) {
        first.exact_text().into_owned()
    } else {
        String::new()
    }
}

impl Summary {
    fn inspect<'a>(
        items: &'a [Selected],
        cancel: &Cancellation,
        work: Option<&remote::State>,
    ) -> Result<(Self, Vec<&'a Selected>), String> {
        let mime = super::mime::Db::load();
        let mut counts = [0usize; KIND_NAMES.len()];
        let (mut bytes, mut newest, mut oldest) = (0u64, None::<i64>, None::<i64>);
        let mut folders = Vec::new();
        for item in items {
            cancel.check()?;
            if let Some(work) = work {
                work.before(&item.path);
            }
            let meta = item.current()?;
            let group = kind(&meta, mime.lookup(&item.path.to_string_lossy()).unwrap_or(""));
            counts[group as usize] += 1;
            let mtime = meta.mtime();
            if mtime != 0 {
                newest = Some(newest.map_or(mtime, |cur| cur.max(mtime)));
                oldest = Some(oldest.map_or(mtime, |cur| cur.min(mtime)));
            }
            if meta.is_dir() {
                folders.push(item);
            } else {
                bytes = add_bytes(bytes, meta.len())?;
                if let Some(work) = work {
                    work.seed(bytes);
                }
            }
        }
        let kinds = KIND_NAMES
            .iter()
            .filter_map(|(group, _, single, plural)| {
                let n = counts[*group as usize];
                (n > 0).then(|| format!("{} {}", grouped(n), if n == 1 { single } else { plural }))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let newest_text = match newest {
            Some(ts) => super::trashdate::modified_local(ts)?,
            None => String::new(),
        };
        let oldest_text = match oldest {
            Some(ts) => super::trashdate::modified_local(ts)?,
            None => String::new(),
        };
        Ok((
            Self {
                kinds,
                counts,
                parent: shared_parent(items),
                bytes,
                newest: newest_text,
                oldest: oldest_text,
                newest_epoch: newest,
                oldest_epoch: oldest,
                partial: false,
            },
            folders,
        ))
    }

    fn kind_counts_json(&self) -> String {
        let entries: Vec<String> = KIND_NAMES
            .iter()
            .filter_map(|(group, wire, _, _)| {
                let n = self.counts[*group as usize];
                (n > 0).then(|| format!(r#""{wire}":{n}"#))
            })
            .collect();
        format!("{{{}}}", entries.join(","))
    }

    fn fields(&self, done: bool, cancelled: bool) -> String {
        let newest_epoch = self
            .newest_epoch
            .map_or_else(|| "null".into(), |ts| ts.to_string());
        let oldest_epoch = self
            .oldest_epoch
            .map_or_else(|| "null".into(), |ts| ts.to_string());
        format!(
            r#""kinds":"{}","kindCounts":{},"parent":"{}","bytes":{},"newest":"{}","oldest":"{}","newestEpoch":{},"oldestEpoch":{},"partial":{},"done":{}{}"#,
            escape(&self.kinds),
            self.kind_counts_json(),
            escape(&self.parent),
            self.bytes,
            escape(&self.newest),
            escape(&self.oldest),
            newest_epoch,
            oldest_epoch,
            self.partial || cancelled,
            done && !cancelled,
            if cancelled { r#", "cancelled":true"# } else { "" }
        )
    }
}

fn add_bytes(left: u64, right: u64) -> Result<u64, String> {
    left.checked_add(right)
        .ok_or_else(|| "The selected items are too large to total.".into())
}

fn kind(meta: &Metadata, mime: &str) -> Kind {
    if meta.is_dir() {
        Kind::Folder
    } else if meta.file_type().is_symlink() {
        Kind::Link
    } else if !meta.is_file() {
        Kind::Special
    } else if mime.starts_with("text/") {
        Kind::Text
    } else if mime.starts_with("image/") {
        Kind::Image
    } else if mime.starts_with("video/") {
        Kind::Video
    } else if mime.starts_with("audio/") {
        Kind::Audio
    } else {
        Kind::File
    }
}

fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut result = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            result.push(',');
        }
        result.push(digit);
    }
    result
}

// Sample input: {"c":"menuaction","op":"properties","id":7} streams an aggregate for the snapshot, never fresh row indices.
pub(super) fn serve(
    line: &str,
    id: usize,
    items: &[Selected],
    replies: &Sender<OpMsg>,
    cancel: &Cancellation,
) -> bool {
    if id == 0 || field_usize(line, "id") != Some(id) || items.len() < 2 {
        return replies
            .send(OpMsg::Meta {
                line: response(line, Err(SELECTION_CHANGED.into())),
            })
            .is_ok();
    }
    let snap = super::iomount::mount_snapshot().ok();
    let table = snap
        .as_ref()
        .map(|s| std::sync::Arc::clone(&s.table))
        .unwrap_or_else(super::mountinfo::MountTable::empty);
    let mounts = super::walkmounts::remote_mounts_for_selected(items, table);
    if !mounts.is_empty() {
        let body = snap.as_ref().map(|s| &*s.body).unwrap_or("");
        remote::serve(line, items, replies, cancel, body, &mounts)
    } else {
        serve_local(line, items, replies, cancel, None)
    }
}

fn serve_local(
    line: &str,
    items: &[Selected],
    replies: &Sender<OpMsg>,
    cancel: &Cancellation,
    work: Option<&remote::State>,
) -> bool {
    let send = |fields| {
        replies
            .send(OpMsg::Meta {
                line: response(line, fields),
            })
            .is_ok()
    };
    if cancel.check().is_err() {
        return send(Ok(r#""cancelled":true,"partial":true,"done":false"#.into()));
    }
    let (mut summary, folders) = match Summary::inspect(items, cancel, work) {
        Ok(summary) => summary,
        Err(_) if cancel.check().is_err() => {
            return send(Ok(r#""cancelled":true,"partial":true,"done":false"#.into()));
        }
        Err(error) => return send(Err(error)),
    };
    if let Some(work) = work {
        work.metadata(&summary);
    }
    if !folders.is_empty() && !send(Ok(summary.fields(false, false))) {
        return false;
    }
    for &folder in &folders {
        if cancel.check().is_err() {
            return send(Ok(summary.fields(false, true)));
        }
        let (base, partial) = (summary.bytes, summary.partial);
        let mut failure = None;
        let mut cancelled = false;
        let mut due = std::time::Instant::now() + super::opsreq::PROGRESS_EVERY;
        let mut report = |result: Result<menucontents::Counted, String>| match result {
            Ok(counted) => {
                summary.bytes = match add_bytes(base, counted.tally.bytes) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        failure = Some(error);
                        return false;
                    }
                };
                summary.partial = partial || counted.tally.partial;
                cancelled = counted.cancelled;
                if let Some(work) = work {
                    work.progress(&summary);
                }
                if counted.done || cancelled {
                    true
                } else if work.is_none() || std::time::Instant::now() >= due {
                    due = std::time::Instant::now() + super::opsreq::PROGRESS_EVERY;
                    send(Ok(summary.fields(false, false)))
                } else {
                    true
                }
            }
            Err(error) => {
                failure = Some(error);
                true
            }
        };
        let open = match work {
            Some(work) => remote::count(folder, cancel, work, &mut report),
            None => menucontents::count(folder, cancel, super::iomount::BULK_DEADLINE, &mut report),
        };
        if let Some(error) = failure {
            return send(Err(error));
        }
        if !open {
            return false;
        }
        if cancelled || cancel.check().is_err() {
            return send(Ok(summary.fields(false, true)));
        }
    }
    // A replacement or disappearance while a folder was walked cannot publish an exact total for the old selection.
    if !folders.is_empty() {
        for item in items {
            if cancel.check().is_err() {
                return send(Ok(summary.fields(false, true)));
            }
            if let Some(work) = work {
                work.before(&item.path);
            }
            if let Err(error) = item.current() {
                return send(Err(error));
            }
        }
    }
    send(Ok(summary.fields(true, cancel.check().is_err())))
}

#[cfg(test)]
#[path = "menuproperties_w1_tests.rs"]
mod w1_tests;
