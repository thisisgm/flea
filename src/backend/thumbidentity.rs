//! Optional thumbnail request identity, captured once and carried by the existing job.
use super::{thumbed_line, State};
use crate::{
    json::escape,
    jsondoc::{self, Json},
};
use std::{
    io::Write,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

#[derive(Debug)]
pub struct Invalid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub token: String,
    pub path: String,
    pub listing: u64,
}

impl Tag {
    // Sample input: {"c":"thumb","rows":[0],"thumbToken":"7","thumbPath":"/files/photo.png","thumbListing":1}.
    pub fn parse(line: &str) -> Result<Option<Self>, Invalid> {
        let document = jsondoc::parse(line).map_err(|_| Invalid)?;
        let keys = ["thumbToken", "thumbPath", "thumbListing"];
        if keys.iter().all(|key| document.get(key).is_none()) {
            return Ok(None);
        }
        let token = document
            .get("thumbToken")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(Invalid)?;
        let path = document
            .get("thumbPath")
            .and_then(Json::as_str)
            .filter(|s| s.starts_with('/'))
            .ok_or(Invalid)?;
        let Some(Json::Num(listing)) = document.get("thumbListing") else {
            return Err(Invalid);
        };
        let listing = listing.parse().map_err(|_| Invalid)?;
        Ok(Some(Self {
            token: token.into(),
            path: path.into(),
            listing,
        }))
    }

    pub fn line(&self, row: usize, file: &str, ms: f64) -> String {
        let mut line = thumbed_line(row, file, ms);
        line.pop();
        line.push_str(&format!(
            r#","thumbToken":"{}","thumbPath":"{}","thumbListing":{}}}"#,
            escape(&self.token),
            escape(&self.path),
            self.listing
        ));
        line
    }
}

pub struct Options {
    pub cache_only: bool,
    pub refresh: bool,
    pub identity: Option<Tag>,
}
impl From<bool> for Options {
    fn from(cache_only: bool) -> Self {
        Self {
            cache_only,
            refresh: false,
            identity: None,
        }
    }
}

// The path and row are request-time facts, never recovered from a later row mapping.
#[derive(Clone)]
pub struct Reply {
    tag: Tag,
    row: usize,
}
impl Reply {
    pub fn capture(tag: &Tag, row: usize, path: &Path, listing: u64) -> Option<Self> {
        (&*flea::bytename::view(&tag.path) == path && tag.listing == listing).then(|| Self {
            tag: tag.clone(),
            row,
        })
    }
    pub fn line(&self, file: &str, ms: f64) -> String {
        self.tag.line(self.row, file, ms)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TargetStat {
    Known,
    Resolve,
    CacheOnly,
    Refresh,
}

impl TargetStat {
    fn strength(self) -> u8 {
        match self {
            Self::CacheOnly => 0,
            Self::Known | Self::Resolve => 1,
            Self::Refresh => 2,
        }
    }
}

pub struct Replies {
    path: PathBuf,
    mtime: i64,
    listing: u64,
    replies: Vec<Reply>,
    refused: Vec<Reply>,
    finished: bool,
    video: VideoControl,
    target_stat: TargetStat,
}

enum VideoControl {
    Disabled,
    Pending,
    Armed(Arc<OwnedFd>),
    Cancelled,
}
pub type Shared = Arc<Mutex<Replies>>;
pub type Registry = Vec<std::sync::Weak<Mutex<Replies>>>;

// The lists hold plain values with no invariant a panic can break mid-update, so a poisoned lock still yields them.
fn lock(shared: &Mutex<Replies>) -> MutexGuard<'_, Replies> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn attach(st: &State, path: &Path, mtime: i64, reply: &Reply) -> bool {
    // Subscription eligibility uses the original work's version, never a later row mapping.
    let mut refusal = None;
    for shared in st
        .thumb_replies
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
    {
        let mut replies = lock(&shared);
        if replies.finished
            || matches!(replies.video, VideoControl::Cancelled)
            || replies.path != path
        {
            continue;
        }
        // Already answered refusals are terminal, so a retry cannot publish or subscribe again.
        if replies
            .replies
            .iter()
            .chain(&replies.refused)
            .any(|old| old.tag == reply.tag && old.row == reply.row)
        {
            return true;
        }
        // A job that reads the target itself was queued under the link's mtime, or under 0 before a window covered the row.
        let same_version = replies.mtime == mtime || replies.target_stat != TargetStat::Known;
        if same_version && replies.listing == reply.tag.listing {
            replies.replies.push(reply.clone());
            return true;
        }
        refusal.get_or_insert_with(|| shared.clone());
    }
    if let Some(shared) = refusal {
        lock(&shared).refused.push(reply.clone());
    }
    false
}

// Whether the job that owns this path in the current listing does less than a request in this mode needs.
pub(in crate::backend) fn does_less(st: &State, path: &Path, mode: TargetStat) -> bool {
    st.thumb_replies
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
        .find_map(|shared| {
            let context = lock(&shared);
            (context.listing == st.generation && context.path == path)
                .then(|| context.target_stat.strength() < mode.strength())
        })
        .unwrap_or(false)
}

// The newest registration for the path owns the row even when two jobs share a cache mtime.
pub(in crate::backend) fn owns_row(st: &State, path: &Path, shared: Option<&Shared>) -> bool {
    let Some(shared) = shared else { return false };
    st.thumb_replies
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
        .find(|candidate| {
            let context = lock(candidate);
            context.listing == st.generation && context.path == path
        })
        .is_some_and(|current| Arc::ptr_eq(&current, shared))
}

pub(in crate::backend) fn any_pending_row(
    asked: &[(PathBuf, usize)],
    registry: &Registry,
    generation: u64,
    mut matches_row: impl FnMut(&Path, usize) -> bool,
) -> bool {
    // A tagged subscriber can outlive the legacy mapping when another job took over its path.
    asked.iter().any(|(path, row)| matches_row(path, *row))
        || registry.iter().filter_map(std::sync::Weak::upgrade).any(|shared| {
            let context = lock(&shared);
            context.listing == generation && !context.finished
                && context.replies.first().is_some_and(|reply| matches_row(&context.path, reply.row))
        })
}

pub fn start(st: &mut State, path: PathBuf, mtime: i64, reply: Option<Reply>) -> Shared {
    st.thumb_replies.retain(|weak| weak.strong_count() > 0);
    let shared = Arc::new(Mutex::new(Replies {
        path,
        mtime,
        listing: st.generation,
        replies: reply.into_iter().collect(),
        refused: Vec::new(),
        finished: false,
        video: VideoControl::Disabled,
        target_stat: TargetStat::Known,
    }));
    st.thumb_replies.push(Arc::downgrade(&shared));
    shared
}

// The pool marks eligibility while it still holds the queue lock, closing the take/cancel race.
pub(crate) fn begin_video(shared: &Shared) {
    lock(shared).video = VideoControl::Pending;
}

pub(crate) fn video_cancelled(shared: &Shared) -> bool {
    matches!(lock(shared).video, VideoControl::Cancelled)
}

pub(crate) fn arm_video(shared: &Shared, reply: &Arc<OwnedFd>) -> bool {
    let mut context = lock(shared);
    if matches!(context.video, VideoControl::Cancelled) {
        return false;
    }
    context.video = VideoControl::Armed(Arc::clone(reply));
    true
}

// Closing the socket and settling cancellation precedes any publish, failure marker or exec retry.
pub(crate) fn finish_video(shared: &Shared) -> bool {
    let mut context = lock(shared);
    if matches!(context.video, VideoControl::Cancelled) {
        return true;
    }
    context.video = VideoControl::Disabled;
    false
}

pub(crate) fn cancel_video(st: &State, path: &Path) -> bool {
    for shared in st
        .thumb_replies
        .iter()
        .rev()
        .filter_map(std::sync::Weak::upgrade)
    {
        let mut context = lock(&shared);
        if context.path != path
            || context.listing != st.generation
            || st.thumb_mtimes.get(path) != Some(&context.mtime)
            || context.finished
            || !context.replies.is_empty()
        {
            continue;
        }
        if !matches!(
            context.video,
            VideoControl::Pending | VideoControl::Armed(_)
        ) {
            continue;
        }
        if let VideoControl::Armed(reply) = &context.video {
            // A broken worker still leaves this job cancelled, never eligible for an exec retry.
            let _ = crate::fdpass::send_byte(reply, crate::backend::thumbworker::CANCEL_VIDEO);
        }
        context.video = VideoControl::Cancelled;
        return true;
    }
    false
}

pub fn retire_row(st: &State, row: usize) {
    for shared in st.thumb_replies.iter().filter_map(std::sync::Weak::upgrade) {
        lock(&shared).replies.retain(|reply| reply.row != row);
    }
}

pub(crate) fn set_target_stat(shared: &Shared, mode: TargetStat) {
    lock(shared).target_stat = mode;
}

pub(crate) fn target_stat(shared: &Shared) -> TargetStat {
    lock(shared).target_stat
}

pub fn retire_all(st: &mut State) {
    st.thumb_replies.retain(|weak| match weak.upgrade() {
        Some(shared) => {
            lock(&shared).replies.clear();
            true
        }
        _ => false,
    });
}

pub fn complete(
    out: &mut impl Write,
    st: &mut State,
    shared: &Option<Shared>,
    file: &str,
    ms: f64,
) -> bool {
    let Some(shared) = shared else { return false };
    let replies = {
        let mut context = lock(shared);
        context.finished = true;
        std::mem::take(&mut context.replies)
    };
    st.thumb_replies.retain(|weak| {
        weak.upgrade()
            .is_some_and(|live| !Arc::ptr_eq(&live, shared))
    });
    let observed = !replies.is_empty();
    for reply in replies {
        writeln!(out, "{}", reply.line(file, ms)).ok();
    }
    observed
}
