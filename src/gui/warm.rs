use crate::prefetch;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

// The page-cache list and the gvfs head start a main window launch hands its window; see AGENTS.md "The first window".
#[derive(Default)]
pub(super) struct Warm {
    list: Option<PathBuf>,
    helper: Option<prefetch::helper::Helper>,
    gvfs: Option<(PathBuf, u64)>,
    child: Option<std::process::Child>,
}

impl Warm {
    // Before anything else, and while this process has one thread: the readahead runs beside the rest of the launch.
    pub(super) fn launch(binary: &Path) -> Self {
        let list = prefetch::list_path();
        let recorded = list.clone().filter(|path| path.is_file());
        Warm {
            helper: prefetch::helper::Helper::start(recorded, binary),
            list,
            ..Default::default()
        }
    }

    // A gvfs start adds a second child for gio's listing, which also reads the pages when there is no helper.
    pub(super) fn gvfs_start(&mut self, start: Option<&str>) {
        let Some(start) = start else { return };
        let Some(prepared) = crate::gvfsprefetch::prepare(start) else {
            return;
        };
        let list = self.list.as_deref().filter(|_| self.helper.is_none());
        self.child = crate::gui::spawn_warm(list, Some((start, prepared.0.as_path())));
        self.gvfs = self.child.is_some().then_some(prepared);
    }

    // The driver choice is final once the child's environment is built, so the helper can read the driver now.
    pub(super) fn tell_filter(&mut self, cmd: &Command) {
        if let Some(helper) = &mut self.helper {
            let name = OsStr::new(flea::vulkan_env::DISABLE);
            let set = cmd.get_envs().find(|(key, _)| *key == name);
            let filter = match set {
                Some((_, value)) => value.map(OsStr::to_owned),
                None => std::env::var_os(name),
            };
            helper.tell_filter(&filter.unwrap_or_default().to_string_lossy());
        }
    }

    fn pids(&self) -> Vec<i32> {
        let helper = self.helper.as_ref().map(prefetch::helper::Helper::pid);
        let child = self.child.as_ref().map(|child| child.id() as i32);
        helper.into_iter().chain(child).collect()
    }

    // exec failed, so the children are still this process's to collect.
    pub(super) fn reap(&self) {
        flea::launch_child::reap(&self.pids());
    }

    pub(super) fn hand_to(&self, cmd: &mut Command, start: Option<&str>) {
        let pids = self.pids();
        if !pids.is_empty() {
            cmd.env(
                flea::launch_child::WARM_PID,
                flea::launch_child::render(&pids),
            );
        }
        if let Some(list) = &self.list {
            cmd.env(prefetch::LIST_ENV, list);
            // exec keeps this pid, so it is the window's own, and its backend records the window's pages.
            cmd.env(prefetch::SHELL_ENV, std::process::id().to_string());
        }
        if let Some((dest, start_ms)) = &self.gvfs {
            cmd.env(crate::gvfsprefetch::PREFETCH_ENV, dest);
            // The window's backend inherits this, so the first scan of this path can adopt the file.
            cmd.env(
                crate::gvfsprefetch::PATH_ENV,
                flea::bytename::exact(start.unwrap_or_default()),
            );
            cmd.env(crate::gvfsprefetch::START_ENV, start_ms.to_string());
        }
    }
}
