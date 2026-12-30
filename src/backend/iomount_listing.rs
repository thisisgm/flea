// Listing I/O shared by the bounded scanner and deadline-bound direct callers.
use super::{call_with_flag, call_with_flag_in, CALL_DEADLINE, STUCK_TTL};
use crate::backend::{
    dirsize::Known, events::Event, events::Sender, mime::Db, mountinfo::MountTable, ordering,
    outline::OpenPaths, picker::FileFilter, watch::WatchLease,
};
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

// One listing's syscalls, computed on a worker with the listing, never on the loop.
pub struct ListOut {
    pub listing: crate::backend::listing::Listing,
    pub read_ms: f64,
    pub sort_ms: f64,
    pub sized: crate::backend::dirsize::SortSizes,
    // What a local order started from, whose walks the loop keeps once the answer is out.
    pub known: Option<Arc<crate::backend::dirsize::Known>>,
    pub dev: u64,
    pub writable: bool,
    pub first_metas: Vec<crate::backend::meta::Meta>,
    pub first_start: usize,
    pub first_ms: f64,
    pub watch_wd: i32,
    pub watch_mount: std::path::PathBuf,
}
// A failed listing carries its mode for the denial tile, or zero when no stat ran, with the armed descriptor or -1 when none needs removing.
#[derive(Debug)]
pub struct ListErr {
    pub error: FleaError,
    pub mode: u32,
    pub watch_wd: i32,
}
// The loop gave up first, so every descriptor the scan armed, expanded children included, goes back for its guarded drop.
pub(super) fn hand_back_late(
    out: &Result<ListOut, ListErr>,
    tx: &crate::backend::events::Sender<crate::backend::events::Event>,
) {
    if let Ok(done) = out {
        for &wd in &done.listing.outline_watches {
            let _ = tx.send(crate::backend::events::Event::AbandonWatch(wd));
        }
    }
    let wd = match out {
        Ok(done) => done.watch_wd,
        Err(failed) => failed.watch_wd,
    };
    if wd >= 0 {
        let _ = tx.send(crate::backend::events::Event::AbandonWatch(wd));
    }
}
// Sample request: {"c":"list","path":"/hung/dir","first":350,"hidden":false} on an nfs mount.
// Eight inputs: the request fields plus the mount table they classify against.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn list_dir(
    path: String,
    hidden: bool,
    first: usize,
    line: String,
    mime: std::sync::Arc<crate::backend::mime::Db>,
    fd: std::ffi::c_int,
    loop_tx: crate::backend::events::Sender<crate::backend::events::Event>,
    body: &str,
) -> Result<ListOut, ListErr> {
    list_dir_known(
        path,
        hidden,
        first,
        line,
        mime,
        WatchLease::raw(fd),
        loop_tx,
        body,
        Default::default(),
    )
}

// What every folder one list request reads shares, parsed from its line once.
pub(crate) struct Ask {
    hidden: bool,
    filter: Option<FileFilter>,
    order: Result<ordering::Request, &'static str>,
    pub(in crate::backend) open: OpenPaths,
    mime: Arc<Db>,
    watch: WatchLease,
    pub(crate) loop_tx: Sender<Event>,
    known: Arc<Known>,
    base: PathBuf,
    // The full parsed mount table shared by every folder open in place, so symlinks to any remote mount stay guarded.
    mounts: OnceLock<Arc<MountTable>>,
    recovery: Arc<crate::backend::meta::reach::Recovery>,
}

impl Ask {
    #[allow(clippy::too_many_arguments)]
    fn new(
        path: &str,
        hidden: bool,
        line: &str,
        mime: Arc<Db>,
        watch: WatchLease,
        loop_tx: Sender<Event>,
        known: Arc<Known>,
        seed: Option<Arc<MountTable>>,
    ) -> Arc<Self> {
        let mounts = OnceLock::new();
        if let Some(table) = seed {
            let _ = mounts.set(table);
        }
        Arc::new(Self {
            hidden,
            filter: FileFilter::from_line(line),
            order: ordering::Request::parse(line),
            open: OpenPaths::from_line(line),
            mime,
            watch,
            loop_tx,
            known,
            base: flea::bytename::exact(path),
            mounts,
            recovery: Arc::default(),
        })
    }

    pub(crate) fn fd(&self) -> std::ffi::c_int {
        self.watch.raw_fd()
    }

    fn mounts(&self) -> &Arc<MountTable> {
        self.mounts
            .get_or_init(|| super::mount_table().unwrap_or_else(|_| MountTable::empty()))
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn list_dir_known(
    path: String,
    hidden: bool,
    first: usize,
    line: String,
    mime: Arc<Db>,
    watch: WatchLease,
    loop_tx: Sender<Event>,
    body: &str,
    known: Arc<Known>,
) -> Result<ListOut, ListErr> {
    let seed = (!body.is_empty()).then(|| {
        super::cached_table_for(body)
            .unwrap_or_else(|| Arc::new(MountTable::parse_shared(Arc::from(body))))
    });
    bounded(path, body, loop_tx.clone(), move |path| {
        let ask = Ask::new(&path, hidden, &line, mime, watch, loop_tx, known, seed);
        scan_root(path, first, &line, &ask)
    })
}

// A queued pass can be superseded before it starts. Return its watch in that case too.
struct Unclaimed(i32, Sender<Event>);

impl Drop for Unclaimed {
    fn drop(&mut self) {
        if self.0 >= 0 {
            let _ = self.1.send(Event::AbandonWatch(self.0));
        }
    }
}

// d_type is available from the ordinary name scan. Only rows that could lead to
// a server need the gate, so unrelated local folders still answer inline.
pub(crate) fn prepare_local(
    job: &crate::backend::listwork::Job, mime: Arc<Db>, watch: WatchLease, tx: Sender<Event>,
    known: Arc<Known>, table: Arc<MountTable>,
) -> Result<(bool, impl FnOnce() -> Result<ListOut, ListErr> + Send + 'static), ListErr> {
    use crate::backend::meta::reach;
    let (path, line, first) = (job.path.clone(), job.line.clone(), job.first);
    let ask = Ask::new(&path, job.hidden, &line, mime, watch, tx.clone(), known, Some(table));
    let (wd, listing, ms) = names(&path, &ask.base, &ask)?;
    let mut guard = Unclaimed(wd, tx);
    let away = listing.spans.iter().any(|span| span.is_symlink())
        || !crate::backend::outline::open_paths(&line).is_empty()
        || reach::with_mounts(ask.mounts(), || reach::served(&ask.base, &listing, 0..listing.len()));
    Ok((away, move || {
        let out = order_folder(path, &ask.base, &ask, wd, listing, ms)
            .and_then(|out| finish_root(out, first, &line, &ask));
        guard.0 = -1;
        drop(guard);
        out
    }))
}

// A folder open in place, read under the same bound as the listed one; true when the folders open inside it are already drawn.
pub(crate) fn list_open(path: &Path, ask: &Arc<Ask>) -> Result<(ListOut, bool), ListErr> {
    let mounts = ask.mounts();
    // A remote folder draws its own open folders on its worker, so its one deadline covers them all.
    let remote = super::is_remote_in(path, mounts);
    let shared = Arc::clone(ask);
    let text = path.exact_text().into_owned();
    bounded_in(text, mounts, ask.loop_tx.clone(), move |path| {
        let base = flea::bytename::exact(&path);
        let mut out = scan_folder(path, &base, &shared)?;
        if remote {
            crate::backend::outline::expand(&mut out, &base, &shared);
        }
        Ok(out)
    })
    .map(|out| (out, remote))
}

fn finish_bounded(res: Result<Result<ListOut, ListErr>, FleaError>) -> Result<ListOut, ListErr> {
    res.map_err(|error| ListErr {
        error,
        mode: 0,
        watch_wd: -1,
    })
    .and_then(|inner| inner)
}

fn bounded(
    path: String,
    body: &str,
    late_tx: Sender<Event>,
    scan: impl FnOnce(String) -> Result<ListOut, ListErr> + Send + 'static,
) -> Result<ListOut, ListErr> {
    let path_buf = flea::bytename::exact(&path);
    finish_bounded(call_with_flag(
        &path_buf,
        body,
        "scan",
        CALL_DEADLINE,
        STUCK_TTL,
        move |out: Result<ListOut, ListErr>| hand_back_late(&out, &late_tx),
        move || scan(path),
    ))
}

fn bounded_in(
    path: String,
    table: &MountTable,
    late_tx: Sender<Event>,
    scan: impl FnOnce(String) -> Result<ListOut, ListErr> + Send + 'static,
) -> Result<ListOut, ListErr> {
    let path_buf = flea::bytename::exact(&path);
    finish_bounded(call_with_flag_in(
        &path_buf,
        table,
        "scan",
        CALL_DEADLINE,
        STUCK_TTL,
        move |out: Result<ListOut, ListErr>| hand_back_late(&out, &late_tx),
        move || scan(path),
    ))
}

// The bounded listing scanner owns this read through its late reply; no second timeout worker is started.
pub(crate) fn scan_dir(
    path: String,
    hidden: bool,
    first: usize,
    line: String,
    mime: Arc<Db>,
    watch: WatchLease,
    loop_tx: Sender<Event>,
) -> Result<ListOut, ListErr> {
    let ask = Ask::new(
        &path,
        hidden,
        &line,
        mime,
        watch,
        loop_tx,
        Default::default(),
        None,
    );
    scan_root(path, first, &line, &ask)
}

// The listed folder alone answers a first window, a device and the mount its watch reports against.
fn scan_root(path: String, first: usize, line: &str, ask: &Arc<Ask>) -> Result<ListOut, ListErr> {
    let base = &ask.base;
    let out = scan_folder(path, base, ask)?;
    finish_root(out, first, line, ask)
}

fn finish_root(mut out: ListOut, first: usize, line: &str, ask: &Arc<Ask>) -> Result<ListOut, ListErr> {
    let base = &ask.base;
    crate::backend::meta::reach::with_mounts(ask.mounts(), || {
        crate::backend::outline::expand(&mut out, base, ask);
    });
    // Trim the final listing after filtering and outline expansion.
    out.listing.trim();
    out.dev = if out.listing.base_dev != 0 || crate::backend::gvfslist::is_gvfs(base) {
        out.listing.base_dev
    } else {
        crate::backend::fsinfo::dev_of(base)
    };
    let select = crate::json::field_str(line, "select");
    out.first_start = out.listing.first_start(base, select.as_deref(), first);
    (out.first_metas, out.first_ms) = crate::backend::meta::reach::with_mounts(ask.mounts(), || {
        crate::backend::meta::stat_range(base, &out.listing, out.first_start, first)
    });
    out.watch_mount = crate::backend::watch::live_mount_of(base);
    Ok(out)
}

// One folder's own rows, filtered and ordered, before any folder open inside it joins them.
fn scan_folder(path: String, base: &Path, ask: &Ask) -> Result<ListOut, ListErr> {
    let (wd, listing, read_ms) = names(&path, base, ask)?;
    order_folder(path, base, ask, wd, listing, read_ms)
}

fn names(path: &str, base: &Path, ask: &Ask) -> Result<(i32, crate::backend::listing::Listing, f64), ListErr> {
    let wd = crate::backend::watch::Watch::add_raw(ask.fd(), base);
    let failed = |error, mode| ListErr {
        error,
        mode,
        watch_wd: wd,
    };
    let (listing, read_ms) = crate::backend::scan::scan(path, ask.hidden).map_err(|error| {
        let mode = crate::backend::scan::mode_after(path, &error);
        failed(error, mode)
    })?;
    Ok((wd, listing, read_ms))
}

fn order_folder(
    path: String, base: &Path, ask: &Ask, wd: i32, mut listing: crate::backend::listing::Listing, read_ms: f64,
) -> Result<ListOut, ListErr> {
    let _ = listing.row_recovery.set(Arc::clone(&ask.recovery));
    if let Some(filter) = &ask.filter {
        filter.retain(&mut listing, &ask.mime);
    }
    let ordered = match &ask.order {
        Ok(order) => crate::backend::meta::reach::with_mounts(ask.mounts(), || {
            ordering::request_known_prepared(
                &mut listing,
                base,
                &ask.mime,
                order,
                &ask.known,
                crate::backend::meta::PreStat::None,
            )
        }),
        Err(msg) => Err(*msg),
    };
    let (pass_ms, sort_ms, sized) = ordered.map_err(|msg| {
        let error = FleaError {
            where_: "sort".to_string(),
            path: path.clone(),
            msg: msg.to_string(),
        };
        ListErr { error, mode: 0, watch_wd: wd }
    })?;
    // Only a GVFS listing keeps the answer; a local folder is asked again on every sort.
    let writable = listing
        .base_writable
        .unwrap_or_else(|| crate::backend::ops::dir_writable(base));
    Ok(ListOut {
        listing,
        read_ms: read_ms + pass_ms,
        sort_ms,
        sized,
        known: None,
        dev: 0,
        writable,
        first_metas: Vec::new(),
        first_start: 0,
        first_ms: 0.0,
        watch_wd: wd,
        watch_mount: Default::default(),
    })
}

#[cfg(test)]
#[path = "iomount_listing_tests.rs"]
mod tests;
