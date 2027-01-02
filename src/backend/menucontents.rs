// Properties on a folder counts its contents with the folder size walker, on the menu worker and under the request's own cancel.
#[cfg(test)]
use super::dirsize::{walk_core, walk_counted};
use super::dirsize::{walk_counted_expected, Progress, Tally};
use super::menu_actions::{response, Selected};
use super::opsreq::{OpMsg, PROGRESS_EVERY};
use super::trashmanifest::Cancellation;
use crate::json::field_usize;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

#[path = "menucontents_remote.rs"]
mod remote;
#[path = "menucontents_seams.rs"]
mod seams;

use seams::{after_local_walk, before_local_walk, test_pace};
#[cfg(test)]
pub(crate) use seams::{test_hold_pace, test_hold_silence};

// Sample input: {"c":"menuaction","op":"contents","id":4} answers a progress line every PROGRESS_EVERY, then one final line.
// False once the receiver is gone, so the worker ends with it.
pub(super) fn serve(
    line: &str,
    id: usize,
    items: &[Selected],
    replies: &Sender<OpMsg>,
    cancel: &Cancellation,
) -> bool {
    serve_with_deadline(
        line,
        id,
        items,
        replies,
        cancel,
        super::iomount::BULK_DEADLINE,
    )
}

// The bulk deadline bounds a folder with a remote mount at or below it; any other walks inline exactly as before.
fn serve_with_deadline(
    line: &str,
    id: usize,
    items: &[Selected],
    replies: &Sender<OpMsg>,
    cancel: &Cancellation,
    deadline: Duration,
) -> bool {
    if id == 0 || field_usize(line, "id") != Some(id) || items.len() != 1 {
        return send(
            replies,
            line,
            Err(super::menu_actions::SELECTION_CHANGED.into()),
        );
    }
    count(&items[0], cancel, deadline, &mut |result| {
        send(
            replies,
            line,
            result.map(|counted| {
                let fields = fields(&counted.tally, counted.done);
                if counted.cancelled {
                    format!(r#"{},"cancelled":true"#, fields)
                } else {
                    fields
                }
            }),
        )
    })
}

// The same walk feeds one folder's contents or a multi-item Properties total.
pub(super) struct Counted {
    pub tally: Tally,
    pub done: bool,
    pub cancelled: bool,
}
pub(super) type Report<'a> = &'a mut dyn FnMut(Result<Counted, String>) -> bool;

pub(super) fn count(
    item: &Selected,
    cancel: &Cancellation,
    deadline: Duration,
    report: Report<'_>,
) -> bool {
    let body = super::iomount::mount_body();
    let mounts = super::walkmounts::remote_mounts_under(&item.path, &body);
    if mounts.is_empty() {
        count_local(item, cancel, report)
    } else if super::walkmounts::stuck_among(&mounts).is_some() {
        report(Ok(Counted {
            tally: Tally {
                bytes: 0,
                items: 0,
                partial: true,
                linked: false,
            },
            done: true,
            cancelled: false,
        }))
    } else {
        remote::serve_remote(item, cancel, deadline, &body, &mounts, report)
    }
}

fn send(replies: &Sender<OpMsg>, line: &str, fields: Result<String, String>) -> bool {
    replies
        .send(OpMsg::Meta {
            line: response(line, fields),
        })
        .is_ok()
}

fn count_local(item: &Selected, cancel: &Cancellation, report: Report<'_>) -> bool {
    match item.current() {
        Ok(meta) if meta.is_dir() => (),
        Ok(_) => return report(Err("Only a folder has contents to count.".into())),
        Err(error) => return report(Err(error)),
    }
    let open = AtomicBool::new(true);
    let pace = test_pace();
    // A progress line nobody takes ends the walk at once instead of counting for nobody.
    let stopped = || {
        if let Some(pace) = pace {
            std::thread::sleep(pace);
        }
        cancel.check().is_err() || !open.load(Ordering::Relaxed)
    };
    let mut progress_report = |tally: &Tally| {
        if !report(Ok(Counted {
            tally: *tally,
            done: false,
            cancelled: false,
        })) {
            open.store(false, Ordering::Relaxed);
        }
    };
    let progress = Progress {
        every: PROGRESS_EVERY,
        report: &mut progress_report,
        entering: None,
    };
    before_local_walk(&item.path);
    let tally = walk_counted_expected(&item.path, item.expected_dev_ino(), &stopped, Some(progress));
    after_local_walk(&item.path);
    // A cancelled walk is a floor and never says done; close has already told the card to leave.
    let cancelled = stopped();
    if !open.load(Ordering::Relaxed) {
        return false;
    }
    // Never publish an exact terminal total if the local root identity changed before or after the walk.
    if !cancelled && !tally.partial {
        match item.current() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return report(Err("Selected item changed; reopen the menu.".into())),
            Err(error) => return report(Err(error)),
        }
    }
    report(Ok(Counted {
        tally,
        done: !cancelled,
        cancelled,
    }))
}

fn fields(tally: &Tally, done: bool) -> String {
    format!(
        r#""bytes":{},"items":{},"partial":{},"done":{}"#,
        tally.bytes, tally.items, tally.partial, done
    )
}

#[cfg(test)]
#[path = "menucontents_mounts_tests.rs"]
mod mounts_tests;
#[cfg(test)]
#[path = "menucontents_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "menucontents_w1_tests.rs"]
mod w1_tests;
