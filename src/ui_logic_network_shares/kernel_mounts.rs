//! Network mount rows, retaining CIFS ancestry so an automatic child is not another share.
use super::{
    fstab::{Entry, Listing},
    mounts::inside,
    rail::unescape,
};
use crate::backend::netfs;
use std::collections::{HashMap, HashSet};

struct Mount {
    id: Option<u64>,
    parent: Option<u64>,
    root: String,
    path: String,
    fstype: String,
    source: String,
}

impl Mount {
    // Sample: "101 100 0:41 / /mnt/mac/Docs rw - cifs //mac/share/Docs rw".
    fn parse(line: &str) -> Option<Self> {
        let (head, tail) = line.split_once(" - ")?;
        let mut fields = head.split_ascii_whitespace();
        let id = fields.next()?.parse().ok();
        let parent = fields.next()?.parse().ok();
        fields.next()?;
        let root = unescape(fields.next()?);
        let path = unescape(fields.next()?);
        let mut tail = tail.split_ascii_whitespace();
        Some(Self {
            id,
            parent,
            root,
            path,
            fstype: tail.next()?.into(),
            source: unescape(tail.next().unwrap_or_default()),
        })
    }

    fn visible(&self) -> bool {
        netfs::is_network_fstype(&self.fstype)
            && !crate::gvfs_paths::is_bridge_type(&self.fstype)
            && shown_path(&self.path)
    }

    fn autofs(&self) -> bool {
        self.fstype == "autofs"
    }

    fn cifs(&self) -> bool {
        ["cifs", "smb2", "smb3", "smbfs"]
            .iter()
            .any(|kind| self.fstype.eq_ignore_ascii_case(kind))
    }

    /// Whether this is a mount of the entry's own source; a CIFS child or bind mount below that share is not.
    fn serves(&self, entry: &Entry) -> bool {
        let remote = self.cifs().then(|| self.remote_path()).flatten();
        let source = remote.as_ref().unwrap_or(&self.source);
        source.trim_end_matches('/') == entry.source.trim_end_matches('/')
            && family(&self.fstype) == family(&entry.fstype)
    }

    fn continues(&self, parent: &Self) -> bool {
        if !self.cifs() || !parent.cifs() {
            return false;
        }
        let Some(relative) = self.path.strip_prefix(parent.path.trim_end_matches('/')) else {
            return false;
        };
        if !relative.starts_with('/') {
            return false;
        }
        let (Some(child), Some(parent)) = (self.remote_path(), parent.remote_path()) else {
            return false;
        };
        child == format!("{parent}{relative}")
    }

    // A non-root VFS root is relative to the UNC share; otherwise CIFS's source carries its prepath.
    // Sample: source "//mac/share", root "/Private" names "//mac/share/Private".
    fn remote_path(&self) -> Option<String> {
        let mut source = self.source.strip_prefix("//")?.splitn(3, '/');
        let host = source.next().filter(|part| !part.is_empty())?;
        let share = source.next().filter(|part| !part.is_empty())?;
        if !self.root.starts_with('/') {
            return None;
        }
        Some(if self.root == "/" {
            self.source.trim_end_matches('/').into()
        } else {
            format!("//{host}/{share}{}", self.root.trim_end_matches('/'))
        })
    }
}

/// One NETWORK row the kernel or fstab knows; an idle automount is named without touching its path.
pub(super) struct Row {
    pub path: String,
    pub fstype: String,
    pub label: Option<String>,
    pub mounted: bool,
}

/// /run is the system's own except for /run/media, where a person's mounts live.
pub(super) fn shown_path(path: &str) -> bool {
    path.starts_with("/run/media/")
        || (path != "/"
            && !["/run", "/proc", "/sys", "/dev"]
                .iter()
                .any(|root| inside(path, root)))
}

pub(super) fn rows(body: &str, fstab: &[Entry]) -> Vec<Row> {
    let mounts: Vec<_> = body.lines().filter_map(Mount::parse).collect();
    let by_id: HashMap<_, _> = mounts
        .iter()
        .enumerate()
        .filter_map(|(index, mount)| mount.id.map(|id| (id, (index, mount))))
        .collect();
    let mut last = HashMap::new();
    for (index, mount) in mounts
        .iter()
        .enumerate()
        .filter(|(_, mount)| mount.visible())
    {
        last.insert(mount.path.as_str(), index);
    }
    let visible: HashSet<_> = last.values().copied().collect();
    let covered = |mount: &Mount| {
        let mut parent = mount.parent;
        // Mountinfo is a tree; a bounded walk also tolerates malformed fixture cycles.
        for _ in 0..mounts.len() {
            let Some((index, ancestor)) = parent.and_then(|id| by_id.get(&id).copied()) else {
                break;
            };
            if visible.contains(&index) && mount.continues(ancestor) {
                return true;
            }
            parent = ancestor.parent;
        }
        false
    };
    let loose: Vec<_> = last
        .values()
        .copied()
        .filter(|index| !covered(&mounts[*index]))
        .collect();
    let moved = moved(&mounts, loose, fstab);
    let mut emitted = HashSet::new();
    let mut rows: Vec<_> = mounts
        .iter()
        .filter(|mount| mount.visible())
        .filter_map(|mount| {
            let index = *last.get(mount.path.as_str())?;
            let latest = &mounts[index];
            let entry = fstab
                .iter()
                .find(|entry| entry.path == latest.path)
                .or_else(|| moved.get(&index).copied());
            // A hidden mount still covers its own CIFS children above, so hiding it never surfaces them.
            let hidden = entry.is_some_and(|entry| entry.listing == Listing::Never);
            (emitted.insert(index) && !hidden && !covered(latest)).then(|| Row {
                path: latest.path.clone(),
                fstype: latest.fstype.clone(),
                label: entry.and_then(|entry| entry.label.clone()),
                mounted: true,
            })
        })
        .collect();
    rows.extend(
        fstab
            .iter()
            .filter(|entry| idle(entry, &mounts))
            .filter(|entry| !moved.values().any(|mounted| mounted.path == entry.path))
            .map(|entry| Row {
                path: entry.path.clone(),
                fstype: entry.fstype.clone(),
                label: entry.label.clone(),
                mounted: false,
            }),
    );
    rows
}

// systemd resolves links in a mountpoint, so fstab's /home/u/nas is /var/home/u/nas in mountinfo where /home is a link.
// The link is never read: an entry with nothing at its own path takes a mount of its source that no entry's path names,
// and only where the two paths read as one relocated mountpoint. Any other mount of that source is a share of its own.
fn moved<'a>(
    mounts: &[Mount],
    mut live: Vec<usize>,
    fstab: &'a [Entry],
) -> HashMap<usize, &'a Entry> {
    let used: HashSet<_> = mounts.iter().map(|mount| mount.path.as_str()).collect();
    let named: HashSet<_> = fstab.iter().map(|entry| entry.path.as_str()).collect();
    live.retain(|index| !named.contains(mounts[*index].path.as_str()));
    live.sort_unstable();
    let mut pairs = Vec::new();
    for entry in fstab.iter().filter(|e| !used.contains(e.path.as_str())) {
        for index in &live {
            let mount = &mounts[*index];
            if mount.serves(entry) && relocated(mounts, &mount.path, &entry.path) {
                pairs.push((tail(&mount.path, &entry.path), *index, entry));
            }
        }
    }
    // One source may be mounted in several places; the paths that end most alike belong together.
    pairs.sort_by_key(|(tail, _, _)| std::cmp::Reverse(*tail));
    let (mut out, mut taken) = (HashMap::new(), HashSet::new());
    for (_, index, entry) in pairs {
        if !out.contains_key(&index) && taken.insert(entry.path.as_str()) {
            out.insert(index, entry);
        }
    }
    out
}

// Sample: "/var/mnt/nas" is "/mnt/nas" below a link to a deeper folder, so one path ends with the whole other one.
// "/data/mounts/nas" is "/mnt/nas" below a renamed parent, which only systemd's own trigger there tells from a namesake.
fn relocated(mounts: &[Mount], live: &str, named: &str) -> bool {
    let shared = tail(live, named);
    // A single shared folder would make the link "/" itself, which cannot be one.
    (shared >= 2 && shared == depth(live).min(depth(named)))
        || (shared >= 1
            && mounts
                .iter()
                .any(|mount| mount.autofs() && mount.path == live))
}

// Sample: 2 for "/mnt/nas" and 0 for "/".
fn depth(path: &str) -> usize {
    path.split('/').filter(|part| !part.is_empty()).count()
}

// How many trailing folders two paths share. Sample: 2 for "/home/u/nas" and "/srv/u/nas".
fn tail(a: &str, b: &str) -> usize {
    a.rsplit('/')
        .zip(b.rsplit('/'))
        .take_while(|(a, b)| !a.is_empty() && a == b)
        .count()
}

// Sample: mountinfo may answer fstab's "nfs" with "nfs4" and its "davfs" with "fuse.davfs2".
fn family(fstype: &str) -> String {
    let fstype = fstype.to_ascii_lowercase();
    match fstype.as_str() {
        "smb2" | "smb3" | "smbfs" => "cifs".into(),
        "nfs4" => "nfs".into(),
        "fuse.davfs2" => "davfs".into(),
        _ => fstype,
    }
}

// An automount trigger stays in mountinfo under its share; any other filesystem there means the path is in use.
fn idle(entry: &Entry, mounts: &[Mount]) -> bool {
    let mut here = mounts
        .iter()
        .filter(|mount| mount.path == entry.path)
        .peekable();
    match entry.listing {
        Listing::Never => false,
        Listing::Triggered => here.peek().is_some() && here.all(Mount::autofs),
        Listing::Always => here.all(Mount::autofs),
    }
}
