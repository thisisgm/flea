//! The launch's saved places and kernel mounts, read beside lsblk so NETWORK draws in frame one and gio refines it in place.
use super::{bookmarks_path, cloud::Sources, *};
use std::{collections::HashMap, io::Read as _, path::Path};

// Cap bookmark reads at 64 KiB and require a regular file so a FIFO or oversized file cannot stall startup.
const MAX_BOOKMARKS_BYTES: u64 = 65_536;

pub(crate) struct Seed {
    pub(super) rows: Vec<RailEntry>,
    pub(super) labels: HashMap<String, String>,
}

fn read_bookmarks(bookmarks: &Path) -> Option<String> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt as _;
    if !std::fs::metadata(bookmarks).ok()?.is_file() {
        return None;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(flea::oflags::O_NONBLOCK);
    let file = opts.open(bookmarks).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BOOKMARKS_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BOOKMARKS_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 <= MAX_BOOKMARKS_BYTES {
        String::from_utf8(bytes).ok()
    } else {
        None
    }
}

impl Seed {
    pub(super) fn read(sources: &Sources, bookmarks: &Path) -> Self {
        let marks = read_bookmarks(bookmarks).unwrap_or_default();
        Self {
            rows: sources.load_rows("", &marks, &sources.read_mountinfo()),
            labels: crate::path::aliases::saved_labels(&marks),
        }
    }
}

/// The off-thread read, which no caller waits on: gio's own rebuild supersedes one that never answers.
pub(crate) struct Probe(async_channel::Receiver<Seed>);

impl Probe {
    pub(crate) fn start() -> Self {
        let (send, ready) = async_channel::bounded(1);
        let _ = std::thread::Builder::new()
            .name("flea-net-seed".into())
            .spawn(move || send.try_send(Seed::read(&Sources::default(), &bookmarks_path())));
        Self(ready)
    }

    #[cfg(test)]
    pub(crate) fn fixture() -> (async_channel::Sender<Seed>, Self) {
        let (send, ready) = async_channel::bounded(1);
        (send, Self(ready))
    }
}

impl Shell {
    /// The first render's last look at both launch probes, so an answer that landed since the mount still makes frame one.
    pub(crate) fn rail_take_seeds(&mut self, cx: &mut Context<Self>) {
        let Some(join) = &mut self.rail else {
            return;
        };
        let network = join.network_seed.take();
        let devices = join.devices.clone();
        if devices.update(cx, |source, cx| source.take_late(cx)) {
            self.rail_tail(cx);
        }
        let Some(Probe(ready)) = network else {
            return;
        };
        if let Ok(seed) = ready.try_recv() {
            self.network_seeded(seed, cx);
            return;
        }
        self.rail_tail(cx);
        let task = cx.spawn(async move |this, cx| {
            if let Ok(seed) = ready.recv().await {
                let _ = this.update(cx, |shell, cx| shell.network_seeded(seed, cx));
            }
        });
        if let Some(network) = self.network() {
            network.tasks.push(task);
        }
    }

    // A rebuild that has started reads the same files again and gio with them, so a later seed has nothing to add.
    fn network_seeded(&mut self, seed: Seed, cx: &mut Context<Self>) {
        let Some(network) = self
            .network()
            .filter(|network| network.rows_generation == 0)
        else {
            return;
        };
        network.sources.keep_order(&seed.rows);
        if self.path_saved_labels(seed.labels) {
            cx.notify();
        }
        if let Some(join) = &self.rail {
            join.devices.update(cx, |source, cx| {
                source.network_discovery(NetworkDiscovery::Seeded, cx)
            });
        }
        self.network_publish(Some(seed.rows), cx);
    }
}
