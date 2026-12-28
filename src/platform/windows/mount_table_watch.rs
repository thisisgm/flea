//! Native Windows logical-drive mount table watcher via `GetLogicalDrives`.
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;

pub struct MountWatch {
    last_mask: u32,
}

impl Default for MountWatch {
    fn default() -> Self {
        Self {
            last_mask: unsafe { GetLogicalDrives() },
        }
    }
}

impl MountWatch {
    pub const EVENTS: i16 = 0;

    pub fn descriptor(&mut self) -> (i32, bool) {
        (-1, false)
    }

    pub fn changed(&mut self, _events: i16) -> bool {
        let cur = unsafe { GetLogicalDrives() };
        if cur != self.last_mask {
            self.last_mask = cur;
            true
        } else {
            false
        }
    }
}

pub fn inotify_reliable(_path: &Path) -> bool {
    true
}
