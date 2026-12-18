//! One bounded bridge ensure; callers run checks off-thread and generation-check every answer.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const FUSE: &str = "gvfsd-fuse";
const LIBEXEC: &[&str] = &[
    "/usr/lib",
    "/usr/libexec",
    "/usr/lib/gvfs",
    "/usr/local/libexec",
    "/usr/local/lib",
    "/run/current-system/sw/libexec",
    "/run/current-system/sw/lib",
];

pub const ENSURE_MS: u64 = 15_000;
pub const STARTING_MS: u64 = 250;
pub const POLL_MS: u64 = 150;

pub fn display_name(label: &str, path: &str) -> String {
    if label.is_empty() {
        path.rsplit('/').next().unwrap_or(path).into()
    } else {
        label.into()
    }
}

pub fn bridge_dir(runtime: &str) -> String {
    if runtime.is_empty() {
        "/run/user/1000/gvfs".into()
    } else {
        format!("{runtime}/gvfs")
    }
}

pub fn needs_bridge(path: &str, root: &str) -> bool {
    !root.is_empty()
        && (path == root
            || path
                .strip_prefix(root)
                .is_some_and(|tail| tail.starts_with('/')))
}

pub fn fuse_argv(binary: &str, dir: &str) -> Vec<String> {
    let path = std::env::var_os("PATH");
    let data = std::env::var_os("XDG_DATA_DIRS").unwrap_or_default();
    fuse_argv_in(
        binary,
        dir,
        path.as_deref(),
        &data,
        LIBEXEC.iter().copied().map(PathBuf::from),
    )
}

fn fuse_argv_in(
    binary: &str,
    dir: &str,
    path: Option<&OsStr>,
    data: &OsStr,
    libexec: impl IntoIterator<Item = PathBuf>,
) -> Vec<String> {
    let program = if binary.is_empty() {
        find_fuse(path, xdg_libexec(data).chain(libexec))
            .map_or_else(|| FUSE.into(), |path| path.to_string_lossy().into_owned())
    } else {
        binary.into()
    };
    vec![program, dir.into(), "-f".into()]
}

// Sample input: "/opt/desktop/share" contributes "/opt/desktop/libexec" and "/opt/desktop/lib".
fn xdg_libexec(data: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(data)
        .filter(|directory| directory.is_absolute() && directory.ends_with("share"))
        .filter_map(|directory| directory.parent().map(Path::to_path_buf))
        .flat_map(|prefix| [prefix.join("libexec"), prefix.join("lib")])
}

fn find_fuse(path: Option<&OsStr>, libexec: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let program = OsStr::new(FUSE);
    crate::runtime_program::find_in(program, path).or_else(|| {
        libexec.into_iter().find_map(|dir| {
            crate::runtime_program::find_in(dir.join(program).as_os_str(), None)
        })
    })
}

#[cfg(test)]
#[test]
fn fuse_resolution_prefers_path_then_checks_distro_libexec() {
    use crate::backend::testdir::TestDir;

    let root = TestDir::new("gvfs-fuse");
    let bin = root.dir("profile/bin");
    let share = root.dir("profile/share");
    let invalid_share = root.dir("ignored/not-share");
    root.dir("ignored/libexec");
    root.script("ignored/libexec/gvfsd-fuse", "#!/bin/sh\n");
    let data = std::env::join_paths([invalid_share.as_path(), Path::new("relative/share"), &share])
        .unwrap();
    assert_eq!(
        xdg_libexec(&data).collect::<Vec<_>>(),
        [root.join("profile/libexec"), root.join("profile/lib")],
    );
    let root_path = "/session/runtime/gvfs";
    let argv = || fuse_argv_in("", root_path, Some(bin.as_os_str()), &data, []);
    root.dir("profile/lib");
    let lib = root.script("profile/lib/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), [lib.to_str().unwrap(), root_path, "-f"]);
    root.dir("profile/libexec");
    let libexec = root.script("profile/libexec/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), [libexec.to_str().unwrap(), root_path, "-f"]);
    let path_daemon = root.script("profile/bin/gvfsd-fuse", "#!/bin/sh\n");
    assert_eq!(argv(), [path_daemon.to_str().unwrap(), root_path, "-f"]);
}

#[cfg(test)]
#[test]
fn missing_fuse_daemon_keeps_the_bare_command() {
    let dir = "/session/runtime/gvfs";
    let missing = fuse_argv_in("", dir, None, OsStr::new(""), []);
    assert_eq!(missing, ["gvfsd-fuse", dir, "-f"]);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Directory,
    File,
    Waiting,
    Classify,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    CheckDirectory,
    CheckFile,
    Start,
    Poll,
    Classify,
    Ready(bool),
    Show,
    Failed,
    Busy,
}
#[derive(Debug, Default)]
pub struct Bridge {
    pub phase: Phase,
    pub starts: usize,
    due: u64,
    show: u64,
    poll: u64,
    shown: bool,
}

impl Bridge {
    pub fn ensure(&mut self, now: u64) -> Action {
        if self.phase != Phase::Idle {
            return Action::Busy;
        }
        self.phase = Phase::Directory;
        self.due = now + ENSURE_MS;
        self.show = now + STARTING_MS;
        self.shown = false;
        Action::CheckDirectory
    }
    pub fn checked(&mut self, found: bool, now: u64) -> Option<Action> {
        match self.phase {
            Phase::Directory if found => {
                self.cancel();
                Some(Action::Ready(true))
            }
            Phase::Directory => {
                self.phase = Phase::File;
                Some(Action::CheckFile)
            }
            Phase::File if found => {
                self.cancel();
                Some(Action::Ready(false))
            }
            Phase::File => {
                self.phase = Phase::Waiting;
                self.starts += 1;
                self.poll = now + POLL_MS;
                Some(Action::Start)
            }
            Phase::Waiting if found => {
                self.phase = Phase::Classify;
                Some(Action::Classify)
            }
            Phase::Waiting => {
                self.poll = now + POLL_MS;
                None
            }
            Phase::Classify => {
                self.cancel();
                Some(Action::Ready(found))
            }
            Phase::Idle => None,
        }
    }
    pub fn tick(&mut self, now: u64) -> Vec<Action> {
        if self.phase == Phase::Idle {
            return Vec::new();
        }
        if now >= self.due {
            self.cancel();
            return vec![Action::Failed];
        }
        let mut out = Vec::new();
        if self.phase == Phase::Waiting {
            if !self.shown && now >= self.show {
                self.shown = true;
                out.push(Action::Show);
            }
            if now >= self.poll {
                self.poll = now + POLL_MS;
                out.push(Action::Poll);
            }
        }
        out
    }
    pub fn deadline(&self) -> Option<u64> {
        (self.phase != Phase::Idle).then(|| {
            if self.phase == Phase::Waiting {
                self.due
                    .min(self.poll)
                    .min(if self.shown { self.due } else { self.show })
            } else {
                self.due
            }
        })
    }
    pub fn cancel(&mut self) {
        self.phase = Phase::Idle;
    }
}
