// Request independence and quit-grace rules while a remote directory scan is pending.
use crate::backend::events::{Event, Sender};
use crate::backend::proto::{parse_request, Request};
use std::collections::VecDeque;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

// Piped list-then-quit finishes fast scans in full; a dead mount leaves after this grace.
pub(crate) const QUIT_WAIT: Duration = Duration::from_secs(1);

#[cfg(test)]
thread_local! {
    static TEST_QUIT_WAIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn quit_wait() -> Duration {
    #[cfg(test)]
    if let Some(wait) = TEST_QUIT_WAIT.with(|slot| slot.get()) {
        return wait;
    }
    QUIT_WAIT
}

#[cfg(test)]
pub(crate) struct QuitWaitGuard(Option<Duration>);

#[cfg(test)]
impl Drop for QuitWaitGuard {
    fn drop(&mut self) {
        TEST_QUIT_WAIT.with(|slot| slot.set(self.0));
    }
}

#[cfg(test)]
pub(crate) fn test_hold_quit_wait(wait: Duration) -> QuitWaitGuard {
    QuitWaitGuard(TEST_QUIT_WAIT.with(|slot| slot.replace(Some(wait))))
}

// The one timer behind a waiting quit; dropping it with the gate wakes its thread, so none outlives the loop.
#[derive(Default)]
pub(crate) struct QuitGrace(Option<std::sync::mpsc::Sender<()>>);

impl QuitGrace {
    // Armed once: a read that starts after the quit shares the grace already running.
    pub(crate) fn arm(&mut self, answers: &Sender<Event>) {
        if self.0.is_some() {
            return;
        }
        let (cancel, cancelled) = channel();
        let (answers, wait) = (answers.clone(), quit_wait());
        let timer = std::thread::Builder::new().spawn(move || {
            if cancelled.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                let _ = answers.send(Event::QuitScan);
            }
        });
        self.0 = timer.is_ok().then_some(cancel);
    }

    pub(crate) fn armed(&self) -> bool {
        self.0.is_some()
    }
}

pub(crate) fn is_quit(line: &str) -> bool {
    matches!(parse_request(line), Request::Quit)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Always,
    Op,
    RowOp,
    Wait,
}

fn guarded_op(line: &str, rows: &[usize]) -> Kind {
    if rows.is_empty() && crate::json::field_usize(line, "listing").is_none() {
        Kind::Op
    } else {
        Kind::RowOp
    }
}

fn classify(line: &str) -> Kind {
    match parse_request(line) {
        // Global or explicit-path reads and controls never depend on the pending listing.
        Request::Nearby { .. }
        | Request::NetworkAddress { .. }
        | Request::Git { .. }
        | Request::Plugins { .. }
        | Request::Picker { .. }
        | Request::Rclone { .. }
        | Request::Actions { .. }
        | Request::TrashBrowse { .. }
        | Request::TrashThumb { .. }
        | Request::TrashThumbCancel { .. }
        | Request::Peek { .. }
        | Request::Formats { .. }
        | Request::PdfCopy { .. }
        | Request::OfficePdf { .. }
        | Request::FontLook(_)
        | Request::Shebang { .. }
        | Request::Code(_)
        | Request::CodeClose { .. }
        | Request::Html(_)
        | Request::Model3d(_)
        | Request::Compare(_)
        | Request::LinkTarget { .. }
        | Request::Jump { .. }
        | Request::Devs { .. }
        | Request::ClipSet { .. }
        | Request::ClipGet
        | Request::ClipImage { .. }
        | Request::ClipClear { .. }
        | Request::ClipWatch
        | Request::TransferCancel { .. }
        | Request::Flash(_)
        | Request::Unknown => Kind::Always,
        // Explicit-path writes and ops answer immediately unless a deferred op waits ahead of them.
        Request::MkDir { .. }
        | Request::NewFile { .. }
        | Request::Rename { .. }
        | Request::BulkRename { .. }
        | Request::Duplicate { .. }
        | Request::Undo
        | Request::Redo
        | Request::Permissions { .. }
        | Request::PermissionsBatch { .. }
        | Request::PasteImage(_)
        | Request::Archive { .. }
        | Request::Convert { .. }
        | Request::PrintConvert(_)
        | Request::LocalSend { .. }
        | Request::AirDrop { .. }
        | Request::Taildrop { .. }
        | Request::Jobs { .. } => Kind::Op,
        Request::Transfer { rows, .. }
        | Request::Collisions { rows, .. }
        | Request::Link { rows, .. }
        | Request::Trash { rows, .. } => guarded_op(line, &rows),
        Request::MenuAction { line: raw, rows } => {
            let tag_op = matches!(
                crate::json::field_str(&raw, "op").as_deref(),
                Some("tagstates" | "settags")
            );
            if !tag_op && crate::json::field_usize(&raw, "cursor").is_none() {
                guarded_op(&raw, &rows)
            } else {
                Kind::RowOp
            }
        }
        Request::SetTags { .. } => Kind::RowOp,
        // Listing, row-indexed, search, and current-folder requests depend on the pending listing.
        Request::List { .. }
        | Request::ListPaths { .. }
        | Request::Window { .. }
        | Request::Filter { .. }
        | Request::FuzzyJump { .. }
        | Request::Sort { .. }
        | Request::Outline { .. }
        | Request::Search { .. }
        | Request::SearchContents { .. }
        | Request::SearchCancel
        | Request::SearchOpen { .. }
        | Request::SearchQuery { .. }
        | Request::SearchClose
        | Request::SearchRemap { .. }
        | Request::Thumb { .. }
        | Request::ThumbWarm
        | Request::ThumbCancel { .. }
        | Request::DirSize { .. }
        | Request::DirSizeCancel { .. }
        | Request::Paths { .. }
        | Request::ImagePaths(_)
        | Request::Locate { .. }
        | Request::LocateMany { .. }
        | Request::Meta { .. }
        | Request::Owner { .. }
        | Request::FsInfo
        | Request::TagStates { .. }
        | Request::Quit => Kind::Wait,
    }
}

pub(crate) fn independent(line: &str, deferred: &VecDeque<String>) -> bool {
    match classify(line) {
        Kind::Always => true,
        Kind::Op => !op_waits(deferred),
        Kind::RowOp | Kind::Wait => false,
    }
}

pub(crate) fn op_waits(deferred: &VecDeque<String>) -> bool {
    deferred
        .iter()
        .any(|queued| matches!(classify(queued), Kind::Op | Kind::RowOp))
}

// The ops that only read, close or prepare; any op not named here counts as a write, so a new one is never dropped.
const READ_OPS: [&str; 13] = [
    "snapshot",
    "close",
    "validate",
    "applications",
    "properties",
    "contents",
    "facts",
    "tagstates",
    "prepareDelete",
    "refreshDelete",
    "checkDelete",
    "providerDestination",
    "inspect",
];

fn writes(line: &str) -> bool {
    matches!(classify(line), Kind::Op | Kind::RowOp)
        && !matches!(parse_request(line), Request::Collisions { .. })
        && !crate::json::field_str(line, "op").is_some_and(|op| READ_OPS.contains(&op.as_str()))
}

// True when a write waits ahead of quit; what was asked after quit never runs.
pub(crate) fn write_waits(deferred: &VecDeque<String>) -> bool {
    deferred
        .iter()
        .take_while(|line| !is_quit(line))
        .any(|line| writes(line))
}

// The events that can put other files under the rows shown.
pub(crate) fn renumbers(event: &Event) -> bool {
    matches!(
        event,
        Event::Contents(_)
            | Event::SearchWalked
            | Event::SearchDelta(_)
            | Event::SearchHeld
            | Event::SearchRefresh
    )
}

// Matches and walks stay held while a request that waits names rows, since they would give those rows new numbers.
pub(crate) fn split_held(deferred: &VecDeque<String>, held: Vec<Event>) -> (Vec<Event>, Vec<Event>) {
    let rows_wait = deferred
        .iter()
        .any(|line| crate::backend::opsdispatch::undowork::names_rows(line));
    held.into_iter()
        .partition(|event| rows_wait && renumbers(event))
}
