use super::view::PluginsPane;
use flea::oflags::{O_DIRECTORY, O_NOFOLLOW};
use gpui::Context;
use std::{
    fs::{File, OpenOptions},
    io::Read,
    path::{Component, Path},
    sync::Arc,
};
#[cfg(unix)]
use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};

const MARK_BYTES: u64 = 64 * 1024;

impl PluginsPane {
    // A community plugin's mark.svg is read once, off the UI thread.
    pub(super) fn load_marks(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<String> = self
            .page
            .plugins()
            .iter()
            .map(|p| p.mark_path.clone())
            .filter(|p| !p.is_empty() && !self.marks.contains_key(p))
            .collect();
        for path in wanted {
            self.marks.insert(path.clone(), None);
            let read = path.clone();
            let renderer = cx.svg_renderer();
            cx.spawn(async move |this, cx| {
                let data = cx
                    .background_executor()
                    .spawn(async move {
                        read_mark(&read).filter(|bytes| renderer.parse_svg(bytes).is_ok())
                    })
                    .await;
                let _ = this.update(cx, |pane, cx| {
                    // An unreadable or malformed mark is kept empty so its plugin falls back cleanly.
                    pane.marks.insert(path, Some(data.unwrap_or_default()));
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

pub(crate) fn read_mark(path: &str) -> Option<Arc<[u8]>> {
    #[cfg(not(unix))]
    {
        let p = Path::new(path);
        if !std::fs::symlink_metadata(p).ok()?.is_file() {
            return None;
        }
        let mut data = Vec::new();
        flea::backend::regfile::open_if_regular(p, 0)
            .ok()?
            .take(MARK_BYTES + 1)
            .read_to_end(&mut data)
            .ok()?;
        return (data.len() as u64 <= MARK_BYTES).then(|| Arc::from(data));
    }
    #[cfg(unix)]
    {
        let mut names = Path::new(path).strip_prefix("/").ok()?.components();
        let Component::Normal(name) = names.next_back()? else {
            return None;
        };
        let mut dir = File::open("/").ok()?;
        for part in names {
            let Component::Normal(part) = part else {
                return None;
            };
            // Hold each directory open so a symlink swapped in after the check cannot redirect the read.
            dir = OpenOptions::new()
                .read(true)
                .custom_flags(O_DIRECTORY | O_NOFOLLOW)
                .open(Path::new(&format!("/proc/self/fd/{}", dir.as_raw_fd())).join(part))
                .ok()?;
        }
        let path = Path::new(&format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name);
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let mut data = Vec::new();
        flea::backend::regfile::open_if_regular(&path, O_NOFOLLOW)
            .ok()?
            .take(MARK_BYTES + 1)
            .read_to_end(&mut data)
            .ok()?;
        (data.len() as u64 <= MARK_BYTES).then(|| Arc::from(data))
    }
}
