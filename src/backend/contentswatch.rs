//! A contents query has its own invalidation while the previous view still owns the listing watch.
use super::{Ask, Event, Sender, Slot};
use crate::backend::watch::WatchLease;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicI32, Ordering}},
};

#[derive(Clone, Copy)]
pub(in crate::backend) enum Departure {
    Vanished,
    Unmounted(i32),
}

pub(in crate::backend) enum ListingNotice {
    Changed(i32),
    Overflow,
}

pub(super) struct Initial {
    pub(super) wd: Arc<AtomicI32>,
    departure: Option<Departure>,
}

impl Default for Initial {
    fn default() -> Self {
        Self { wd: Arc::new(AtomicI32::new(-1)), departure: None }
    }
}

impl Slot {
    pub(in crate::backend) fn initial_active(&self) -> bool {
        self.initial.is_some()
    }

    pub(in crate::backend) fn dirty_initial(&mut self, wd: Option<i32>, hidden: bool) -> bool {
        let observes = self.initial.as_ref().is_some_and(|watch| {
            let armed = watch.wd.load(Ordering::Acquire);
            wd.is_none_or(|wd| armed >= 0 && wd == armed)
        });
        if observes && (!hidden || self.scope.as_ref().is_some_and(|ask| ask.hidden)) {
            self.refresh_due = true;
        }
        observes
    }

    pub(in crate::backend) fn observe_departure(&mut self, event: &Event) {
        let (wd, departure) = match *event {
            Event::Vanished(wd) => (wd, Departure::Vanished),
            Event::Unmounted(wd) => (wd, Departure::Unmounted(wd)),
            _ => return,
        };
        if let Some(initial) = &mut self.initial
            && wd >= 0 && initial.wd.load(Ordering::Acquire) == wd
            && !matches!(initial.departure, Some(Departure::Unmounted(_)))
        {
            initial.departure = Some(departure);
        }
    }

    pub(in crate::backend) fn incoming_departure(&self) -> Option<Departure> {
        self.initial.as_ref().and_then(|initial| initial.departure)
    }

    pub(in crate::backend) fn drop_initial(&mut self) {
        self.initial = None;
        self.refresh_due = false;
    }

    pub(in crate::backend) fn initial_landed(&mut self, tx: &Sender<Event>) -> Result<(), String> {
        self.initial = None;
        self.listing_notice = None;
        self.start(tx)
    }

    pub(in crate::backend) fn written(
        &mut self,
        paths: &[PathBuf],
        standing_base: &Path,
        standing_watched: bool,
        tx: &Sender<Event>,
    ) -> Result<(), String> {
        let incoming = self.initial_active();
        let (ask, base) = if incoming {
            let Some(ask) = &self.scope else { return Ok(()) };
            (ask, flea::bytename::view(&ask.path))
        } else {
            let Some(held) = &self.held else { return Ok(()) };
            (&held.ask, standing_base.into())
        };
        // The standing root's kernel watch already covers direct writes. The incoming scan
        // needs its own record even before that watch is armed.
        if !paths.iter().any(|path| {
            path.strip_prefix(&*base).is_ok_and(|relative| {
                (incoming || !standing_watched || relative.components().count() > 1)
                    && (ask.hidden || relative.components()
                        .all(|part| !crate::backend::watch::quiet_hidden(part.as_os_str().as_encoded_bytes())))
            })
        }) {
            return Ok(());
        }
        if incoming {
            self.refresh_due = true;
            Ok(())
        } else {
            self.refresh(tx)
        }
    }
}

pub(super) fn arm(
    ask: &Ask,
    mounts: &crate::backend::mountinfo::MountTable,
    lease: WatchLease,
    tx: &Sender<Event>,
) -> Option<(i32, PathBuf)> {
    use super::super::{iomount, watch::Watch};
    let path = flea::bytename::exact(&ask.path);
    let mount = iomount::mount_key_plain_in(&path, mounts);
    let root = path.clone();
    let late = tx.clone();
    let wd = iomount::call_with_flag_in(
        &path, mounts, "searchcontents", iomount::CALL_DEADLINE, iomount::STUCK_TTL,
        move |wd| { let _ = late.send(Event::AbandonWatch(wd)); },
        move || Watch::add_raw(lease.raw_fd(), &root),
    ).ok()?;
    Some((wd, mount))
}

// Resolve identity at publication as well as scan start. The remote caller already runs off-loop.
pub(in crate::backend) fn check_root(
    root: &Path,
    mounts: &crate::backend::mountinfo::MountTable,
    snapshot: &super::Snapshot,
) -> Result<Option<PathBuf>, String> {
    use std::io::ErrorKind;
    use std::os::unix::fs::MetadataExt;
    let Some(ino) = snapshot.root_inode else { return Ok(None) };
    let dev = snapshot.dev;
    let path = root.to_path_buf();
    crate::backend::iomount::call_in(root, mounts, "searchcontents", move || {
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_dir() && (meta.dev(), meta.ino()) == (dev, ino) => return Ok(None),
            Ok(_) => {}
            Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(err) => return Err(err.to_string()),
        }
        let parent = path.parent().unwrap_or(Path::new("/"));
        Ok(Some(crate::backend::watch::nearest_parent(parent, Path::is_dir)))
    }).map_err(|err| err.msg)?
}
