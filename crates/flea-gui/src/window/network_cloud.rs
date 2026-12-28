//! The rail's local source paths, read together on its existing mount poll.
use flea::ui_logic_device_rail::RailEntry;
use std::io::Read as _;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(crate) struct Sources {
    pub home: PathBuf,
    pub mountinfo: PathBuf,
    pub fstab: PathBuf,
    pub dropbox: PathBuf,
    /// The rows the launch drew, by rail_key; a rebuild refines them where they stand and adds its own after them.
    drawn: Vec<String>,
}

impl Default for Sources {
    fn default() -> Self {
        let home = if cfg!(test) {
            PathBuf::new()
        } else {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        };
        Self {
            mountinfo: if cfg!(test) {
                PathBuf::new()
            } else {
                "/proc/self/mountinfo".into()
            },
            fstab: fstab_path(),
            dropbox: home.join(".dropbox/info.json"),
            home,
            drawn: Vec::new(),
        }
    }
}

/// The system's fstab; unit fixtures get no path, so the machine's own mounts never reach a test.
pub(crate) fn fstab_path() -> PathBuf {
    if cfg!(test) {
        PathBuf::new()
    } else {
        "/etc/fstab".into()
    }
}

/// Off the UI thread and bounded; a link is followed (NixOS links /etc/fstab into its store), and a missing, oversized or special file reads as no entries.
pub(crate) fn read_fstab(path: &Path) -> String {
    flea::backend::regfile::read_bytes(path, 65_536, 0)
        .map(flea::mount_table::decode)
        .unwrap_or_default()
}

pub(crate) fn read_dropbox(home: &Path, path: &Path) -> String {
    if home.as_os_str().is_empty() {
        return String::new();
    }
    flea::backend::regfile::open_if_regular(path, 0)
        .ok()
        .and_then(|file| {
            let mut text = String::new();
            file.take(65_537).read_to_string(&mut text).ok()?;
            (text.len() <= 65_536).then_some(text)
        })
        .map(|text| flea::ui_logic_send_share::dropbox::account(&text, "").path)
        .unwrap_or_default()
}

pub(crate) fn merge_rows(
    gio: &str,
    marks: &str,
    info: &str,
    fstab: &str,
    home: &str,
    dropbox: &str,
) -> Vec<RailEntry> {
    let mut rows = flea::ui_logic_network_shares::rail::rebuild(
        gio,
        &flea::ui_logic_device_rail::mounts::non_file_bookmarks(marks),
        info,
        fstab,
    );
    let local = flea::ui_logic_network_shares::cloud::rows(info, home, dropbox);
    let at = rows
        .iter()
        .position(|row| !row.path.is_empty())
        .unwrap_or(rows.len());
    rows.splice(at..at, local);
    rows
}

// A kernel or cloud mount is its folder; a gio mount and a saved place are their share's address.
fn rail_key(row: &RailEntry) -> String {
    if row.path.is_empty() {
        flea::ui_logic_device_rail::mounts::normalize(&row.uri)
    } else {
        row.path.clone()
    }
}

impl Sources {
    pub fn keep_order(&mut self, rows: &[RailEntry]) {
        self.drawn = rows.iter().map(rail_key).collect();
    }

    pub fn read_mountinfo(&self) -> String {
        #[cfg(test)]
        if self.mountinfo.as_os_str().is_empty() {
            // Keep readiness real while unit fixtures supply their own network mounts.
            return "1 0 8:1 / / rw - ext4 /dev/root rw\n".into();
        }
        flea::mount_table::read_path(&self.mountinfo).unwrap_or_default()
    }

    pub fn load_rows(&self, gio: &str, marks: &str, info: &str) -> Vec<RailEntry> {
        let mut rows = merge_rows(
            gio,
            marks,
            info,
            &read_fstab(&self.fstab),
            &self.home.to_string_lossy(),
            &read_dropbox(&self.home, &self.dropbox),
        );
        if !self.drawn.is_empty() {
            rows.sort_by_cached_key(|row| {
                let key = rail_key(row);
                let at = self.drawn.iter().position(|drawn| *drawn == key);
                at.unwrap_or(self.drawn.len())
            });
        }
        rows
    }
}
