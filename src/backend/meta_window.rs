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
pub fn stat_window_rows(base: &Path, rows: &[WindowRow], threaded: bool) -> (Vec<Meta>, f64) {
    let mut dir = StatDirectory::new(base);
    dir.defer_links = rows.first().is_some_and(|row| row.defer_links);
    stat_window_rows_with(rows, SLOW_PASS_MS, threaded, |row, buf| {
        window_meta_one(&dir, row, buf)
    })
}
// slow_ms and the serial gate ride along, so vfat and exfat stay serial; tests pass 0 or infinity.
pub(super) fn stat_window_rows_with(
    rows: &[WindowRow],
    slow_ms: f64,
    threaded: bool,
    stat: impl Fn(&WindowRow, &mut NameBuffer) -> Meta + Sync,
) -> (Vec<Meta>, f64) {
    stat_pass(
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
    stat_pass(0, rows.len(), SLOW_PASS_MS, || threaded, |i, buf| {
        if pace.stopped() {
            return zeroes();
        }
        let meta = window_meta_one(&dir, &rows[i], buf);
        pace.beat();
        meta
    })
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
