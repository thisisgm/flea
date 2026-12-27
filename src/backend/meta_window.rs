use super::*;

// One window row's cached gio facts, owned so a remote worker answers from the store with no arena clone.
pub struct WindowRow {
    pub name: String,
    pub(super) defer_links: bool,
    pub cached: Option<CachedRow>,
}
// The store's answer for one row, owned with it: size, mtime and mode ride along, the link target too.
pub struct CachedRow {
    pub size: u64,
    pub mtime: i64,
    pub mode: u32,
    pub target: String,
    pub is_symlink: bool,
    pub base_dev: u64,
}
// The window's own rows and nothing else: a remote worker stats these with no listing clone.
pub fn window_rows(l: &Listing, start: usize, count: usize) -> Vec<WindowRow> {
    let end = start.saturating_add(count).min(l.len());
    let start = start.min(end);
    (start..end)
        .map(|i| WindowRow {
            name: l.name(i).to_string(),
            defer_links: l.search_links,
            cached: l.gio_for(i).map(|g| CachedRow {
                size: g.size,
                mtime: g.mtime,
                mode: g.mode,
                target: l.gio_target(g.name_off).to_string(),
                is_symlink: l.spans.get(i).is_some_and(|s| s.is_symlink()),
                base_dev: l.base_dev,
            }),
        })
        .collect()
}
// Stats only the rows handed over, serial then threaded past SLOW_PASS_MS, so many slow stats overlap while one hung stat still holds the window to the call's deadline.
#[cfg(test)]
pub(in crate::backend) fn stat_window_rows(base: &Path, rows: &[WindowRow], threaded: bool) -> (Vec<Meta>, f64) {
    let mut dir = StatDirectory::new(base);
    dir.defer_links = rows.first().is_some_and(|row| row.defer_links);
    stat_window_rows_with(rows, SLOW_PASS_MS, threaded, |row, buf| {
        window_meta_one(&dir, row, buf)
    })
}
// slow_ms and the serial gate ride along, so vfat and exfat stay serial; tests pass 0 or infinity.
#[cfg(test)]
pub(in crate::backend) fn stat_window_rows_with(
    rows: &[WindowRow],
    slow_ms: f64,
    threaded: bool,
    stat: impl Fn(&WindowRow, &mut NameBuffer) -> Meta + Sync,
) -> (Vec<Meta>, f64) {
    viewport::stat_pass(
        0,
        rows.len(),
        slow_ms,
        || threaded,
        |i, buf| stat(&rows[i], buf),
    )
}
// One row's answer: a cached row from its snapshot, any other by stat, a cached symlink paying one follow-stat.
fn window_meta_one(dir: &StatDirectory<'_>, row: &WindowRow, buf: &mut NameBuffer) -> Meta {
    match &row.cached {
        Some(g) => Meta {
            ino: None,
            birth: None,
            size: g.size,
            mtime: g.mtime,
            mode: g.mode,
            target_is_dir: !dir.defer_links && linked_dir(dir.base, &row.name, g.is_symlink),
            target: g.target.clone(),
            dev: g.base_dev,
            watch: None,
        },
        None => meta_one(dir, &row.name, buf),
    }
}
// Remote window stat: stops early if silence expired, and beats after each finished row.
pub(crate) fn stat_window_rows_paced(
    base: &Path,
    rows: &[WindowRow],
    threaded: bool,
    pace: &crate::backend::iomount::Pace,
) -> (Vec<Meta>, f64) {
    let mut dir = StatDirectory::new(base);
    dir.defer_links = rows.first().is_some_and(|row| row.defer_links);
    remote::stat_pass_paced(0, rows.len(), SLOW_PASS_MS, threaded, Some(pace), |i, buf| {
        window_meta_one(&dir, &rows[i], buf)
    })
}
// Cap post-refill check probes so a window of symlinks or vanished rows hands off to threads.
pub(super) const REFILL_CHECK_ROWS: usize = 4;

// Remote window pass: resets the silence beat per row and refills an expired fuse.sshfs folder once when it pays.
pub(crate) fn stat_window_rows_remote(
    base: &Path,
    rows: &[WindowRow],
    threaded: bool,
    read_ms: Option<f64>,
    folder_rows: usize,
    pace: &crate::backend::iomount::Pace,
) -> (Vec<Meta>, f64, bool) {
    let mut dir = StatDirectory::new(base);
    dir.defer_links = rows.first().is_some_and(|row| row.defer_links);
    stat_window_rows_sshfs_with(
        base,
        rows,
        threaded,
        read_ms,
        folder_rows,
        SLOW_PASS_MS,
        pace.limit_ms(),
        Some(pace),
        |row, buf| {
            let t = Instant::now();
            (
                window_meta_one(&dir, row, buf),
                t.elapsed().as_secs_f64() * 1000.0,
            )
        },
        |folder| remote::drain_dir(folder, Some(pace)),
    )
}
// One stat of the first row tells whether sshfs still holds this folder's answers. When it does not, one read of
// the folder brings them all back, and the next live row tells whether this mount keeps them. Rows of several
// folders go straight to the threads, which sshfs answers side by side.
#[allow(clippy::too_many_arguments)]
pub(super) fn stat_window_rows_sshfs_with(
    base: &Path,
    rows: &[WindowRow],
    threaded: bool,
    read_ms: Option<f64>,
    folder_rows: usize,
    slow_ms: f64,
    limit_ms: f64,
    pace: Option<&crate::backend::iomount::Pace>,
    stat: impl Fn(&WindowRow, &mut NameBuffer) -> (Meta, f64) + Sync,
    refill: impl FnOnce(&Path) -> bool,
) -> (Vec<Meta>, f64, bool) {
    let t = Instant::now();
    let mut out = Vec::with_capacity(rows.len());
    let mut kept_nothing = false;
    let stopped = || pace.is_some_and(crate::backend::iomount::Pace::stopped);
    if !stopped()
        && let Some(folder) = read_ms.and_then(|_| one_folder(rows))
    {
        let mut buf = [0; NAME_BUF_BYTES];
        let mut read = |row: &WindowRow| {
            let answer = stat(row, &mut buf);
            if let Some(active) = pace {
                active.beat();
            }
            answer
        };
        let (meta, first_ms) = read(&rows[0]);
        out.push(meta);
        let dir_path: std::borrow::Cow<'_, Path> = if folder.is_empty() {
            std::borrow::Cow::Borrowed(base)
        } else {
            std::borrow::Cow::Owned(base.join(flea::bytename::text_path(folder)))
        };
        if !stopped()
            && remote::should_refill(first_ms, rows.len() - 1, folder_rows, read_ms, limit_ms)
            && refill(dir_path.as_ref())
        {
            let mut check_ms = 0.0;
            for row in rows[1..].iter().take(REFILL_CHECK_ROWS) {
                if stopped() {
                    break;
                }
                let (meta, row_ms) = read(row);
                let live = meta.mode != 0 && meta.mode & S_IFMT != S_IFLNK;
                out.push(meta);
                if live {
                    kept_nothing = row_ms >= remote::SLOW_ROW_MS;
                    break;
                }
                check_ms += row_ms;
                if check_ms >= slow_ms {
                    break;
                }
            }
        }
    }
    let wait_ms = (slow_ms - t.elapsed().as_secs_f64() * 1000.0).max(0.0);
    let (rest, _) =
        remote::stat_pass_paced(out.len(), rows.len(), wait_ms, threaded, pace, |i, b| {
            stat(&rows[i], b).0
        });
    out.extend(rest);
    (out, t.elapsed().as_secs_f64() * 1000.0, kept_nothing)
}
// The one folder that holds every row, or none when there is nothing to gain from reading it again.
fn one_folder(rows: &[WindowRow]) -> Option<&str> {
    fn parent(row: &WindowRow) -> Option<&str> {
        (!row.name.starts_with('/')).then(|| row.name.rsplit_once('/').map_or("", |(dir, _)| dir))
    }
    let first = rows.first().filter(|_| rows.len() > 1)?;
    let folder = parent(first)?;
    rows.iter()
        .all(|row| row.cached.is_none() && parent(row) == Some(folder))
        .then_some(folder)
}
thread_local! {
    static STAT_PACE: std::cell::RefCell<Option<std::sync::Arc<crate::backend::iomount::Pace>>> =
        const { std::cell::RefCell::new(None) };
}
struct PaceGuard(Option<std::sync::Arc<crate::backend::iomount::Pace>>);
impl Drop for PaceGuard {
    fn drop(&mut self) {
        STAT_PACE.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}
// Scopes a remote sort worker's silence heartbeat onto read_all without changing local callers.
pub(crate) fn with_pace<T>(
    pace: &std::sync::Arc<crate::backend::iomount::Pace>,
    f: impl FnOnce() -> T,
) -> T {
    let prev = STAT_PACE.with(|slot| slot.replace(Some(std::sync::Arc::clone(pace))));
    let _guard = PaceGuard(prev);
    f()
}
pub(super) fn current_pace() -> Option<std::sync::Arc<crate::backend::iomount::Pace>> {
    STAT_PACE.with(|slot| slot.borrow().clone())
}
// The rows of a window whose stat failed: names stay with the zeroes, clamped to the listing like window_rows.
pub(crate) fn lost_window(l: &Listing, start: usize, count: usize) -> Vec<Meta> {
    let end = start.saturating_add(count).min(l.len());
    (start.min(end)..end).map(|_| zeroes()).collect()
}

#[cfg(test)]
#[path = "remote_rows_tests.rs"]
mod remote_rows_tests;

#[cfg(test)]
#[path = "remote_rows_r2_tests.rs"]
mod remote_rows_r2_tests;
