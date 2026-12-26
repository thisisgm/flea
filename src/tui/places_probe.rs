//! Bounded background probes for the TUI Places overlay (ui.json, XDG, mountinfo, lsblk, gio).
use super::paths::parse_gio_local_path;
use super::sources::{has_network_favourite, show_flags, DownloadsProbe, Snapshot};
use crate::uistore::Store;
use flea::bytename::{self, ExactText as _};
use flea::jsondoc::{self as lib_json, Json as LibJson};
use flea::ui_logic_device_rail::{devices, mounts as dev_mounts};
use flea::ui_logic_network_shares::smb;
use flea::ui_logic_rail_places::userdirs;
use std::collections::HashMap;
use std::io::Read;
use std::os::{fd::AsRawFd, unix::process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
use std::time::{Duration, Instant};

const F_GETFL: i32 = 3;
const F_SETFL: i32 = 4;
const KILL_SIGNAL: i32 = 9;
const MAX_OUTPUT: usize = 512 * 1024;
const FILE_LIMIT: usize = 256 * 1024;
const PROBE_WAIT: Duration = Duration::from_millis(2000);
const GIO_INFO_WAIT: Duration = Duration::from_millis(1000);
const REAP_WAIT: Duration = Duration::from_millis(50);
const POLL_STEP: Duration = Duration::from_millis(5);
const MAX_GIO_INFO_MOUNTS: usize = 16;

pub struct ProbeUpdate {
    pub settings_json: Option<String>,
    pub snap: Snapshot,
}

pub enum Poll {
    Pending,
    Ready(Box<ProbeUpdate>),
    Disconnected,
}

pub struct Probe {
    receiver: Receiver<ProbeUpdate>,
    cancel: Arc<AtomicBool>,
}

impl Probe {
    pub fn start(
        store: Option<Store>,
        home: Option<PathBuf>,
        cached_settings_json: String,
    ) -> Option<Self> {
        if cfg!(test) {
            return None;
        }
        let (tx, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("flea-places-probe".into())
            .spawn(move || {
                run_probe(store, home, cached_settings_json, &stopped, tx);
            });
        spawned.ok().map(|_| Self { receiver, cancel })
    }

    #[cfg(test)]
    pub fn from_receiver(receiver: Receiver<ProbeUpdate>) -> Self {
        Self {
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn poll(&self) -> Poll {
        match self.receiver.try_recv() {
            Ok(update) => Poll::Ready(Box::new(update)),
            Err(mpsc::TryRecvError::Empty) => Poll::Pending,
            Err(mpsc::TryRecvError::Disconnected) => Poll::Disconnected,
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn run_probe(
    store: Option<Store>,
    home: Option<PathBuf>,
    cached_settings_json: String,
    stopped: &AtomicBool,
    tx: mpsc::Sender<ProbeUpdate>,
) {
    let fresh_json = store.as_ref().map(|s| crate::jsondoc::render(&s.read()));
    if stopped.load(Ordering::Relaxed) {
        return;
    }
    let effective = lib_json::parse(fresh_json.as_deref().unwrap_or(&cached_settings_json))
        .unwrap_or(LibJson::Null);
    let config = config_dir(home.as_deref());
    let user_dirs = config
        .as_ref()
        .map(|c| read_bounded(&c.join("user-dirs.dirs")))
        .unwrap_or_default();
    if stopped.load(Ordering::Relaxed) {
        return;
    }
    let bookmarks = config
        .as_ref()
        .map(|c| read_bounded(&c.join("gtk-3.0/bookmarks")))
        .unwrap_or_default();
    if stopped.load(Ordering::Relaxed) {
        return;
    }
    let downloads = probe_downloads(home.as_deref(), &user_dirs);
    let mountinfo = read_table(Path::new("/proc/self/mountinfo"));
    let fstab = read_table(Path::new("/etc/fstab"));
    if stopped.load(Ordering::Relaxed) {
        return;
    }
    let mut snap = Snapshot {
        home,
        user_dirs,
        bookmarks,
        downloads,
        mountinfo,
        fstab,
        lsblk: String::new(),
        gio: String::new(),
        gio_paths: HashMap::new(),
    };
    let (show_devices, show_network) = show_flags(&effective);
    let need_gio = show_network || has_network_favourite(&effective);
    if !show_devices && !need_gio {
        if tx
            .send(ProbeUpdate {
                settings_json: fresh_json,
                snap,
            })
            .is_ok()
        {
            crate::tui::wake::ring();
        }
        return;
    }
    if tx
        .send(ProbeUpdate {
            settings_json: fresh_json,
            snap: snap.clone(),
        })
        .is_ok()
    {
        crate::tui::wake::ring();
    }
    if show_devices && !stopped.load(Ordering::Relaxed) {
        snap.lsblk = capture_stdout_within(devices::LSBLK_ARGV, stopped, PROBE_WAIT, false)
            .unwrap_or_default();
    }
    if need_gio && !stopped.load(Ordering::Relaxed) {
        snap.gio = capture_stdout_within(&["gio", "mount", "-l"], stopped, PROBE_WAIT, true)
            .unwrap_or_default();
        if !snap.gio.is_empty() && !stopped.load(Ordering::Relaxed) {
            snap.gio_paths = resolve_mounted_gio_paths(&snap.gio, &snap.mountinfo, stopped);
        }
    }
    if !stopped.load(Ordering::Relaxed)
        && tx
            .send(ProbeUpdate {
                settings_json: None,
                snap,
            })
            .is_ok()
    {
        crate::tui::wake::ring();
    }
}

fn config_dir(home: Option<&Path>) -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(".config")))
}

fn probe_downloads(home: Option<&Path>, user_dirs_text: &str) -> DownloadsProbe {
    let Some(home) = home else {
        return DownloadsProbe::Absent;
    };
    let has_configured = userdirs::user_dirs(user_dirs_text, &home.exact_text())
        .iter()
        .any(|d| d.label_key == "places.row.downloads");
    if has_configured || user_dirs_text.trim().is_empty() || home.join("Downloads").is_dir() {
        DownloadsProbe::Present
    } else {
        DownloadsProbe::Absent
    }
}

fn resolve_mounted_gio_paths(
    gio: &str,
    mountinfo: &str,
    cancel: &AtomicBool,
) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    let mut unresolved_smb = Vec::new();
    for mount in dev_mounts::parse_mounts(gio)
        .into_iter()
        .take(MAX_GIO_INFO_MOUNTS)
    {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let norm = dev_mounts::normalize(&mount.uri);
        if out.contains_key(&norm) {
            continue;
        }
        if let Some(info) = capture_stdout_within(
            &["gio", "info", "--", &mount.uri],
            cancel,
            GIO_INFO_WAIT,
            true,
        ) && let Some(local) = parse_gio_local_path(&mount.uri, &info)
        {
            out.insert(norm, local);
            continue;
        }
        if smb::parts(&mount.uri).is_some() {
            unresolved_smb.push((norm, mount.uri));
        }
    }
    if !unresolved_smb.is_empty() && !cancel.load(Ordering::Relaxed) {
        let entries = gvfs_root_entries(mountinfo);
        if !entries.is_empty() {
            let login = std::env::var("USER").unwrap_or_default();
            for (norm, uri) in unresolved_smb {
                let resolved = smb::resolve(&uri, &entries, &login);
                if !resolved.path.is_empty() {
                    out.insert(norm, bytename::exact(&resolved.path));
                }
            }
        }
    }
    out
}

fn gvfs_root_entries(mountinfo: &str) -> Vec<String> {
    let mut roots = flea::gvfs_paths::roots_from_mountinfo(mountinfo);
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR")
        && !runtime.is_empty()
    {
        let standard = format!("{}/gvfs", runtime.trim_end_matches('/'));
        if !roots.contains(&standard) {
            roots.push(standard);
        }
    }
    let mut entries = Vec::new();
    for root in roots {
        let Ok(read_dir) = std::fs::read_dir(&root) else {
            continue;
        };
        for item in read_dir.flatten() {
            entries.push(item.path().exact_text().into_owned());
        }
    }
    entries
}

pub fn read_bounded(path: &Path) -> String {
    flea::userfile::read_text(path, FILE_LIMIT as u64).unwrap_or_default()
}

// The kernel's mount table and fstab name the same folders, so both keep the bytes of a name that is not UTF-8.
pub(super) fn read_table(path: &Path) -> String {
    flea::backend::regfile::read_bytes(path, FILE_LIMIT as u64, 0)
        .map(flea::mount_table::decode)
        .unwrap_or_default()
}

fn reap_or_detach(mut child: Child) -> Option<ExitStatus> {
    let deadline = Instant::now() + REAP_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL_STEP),
            Ok(None) => {
                let _ = std::thread::Builder::new()
                    .name("flea-places-reap".into())
                    .spawn(move || {
                        let _ = child.wait();
                    });
                return None;
            }
            Err(_) => return None,
        }
    }
}

pub(super) fn capture_stdout_within(
    argv: &[&str],
    cancel: &AtomicBool,
    limit: Duration,
    c_locale: bool,
) -> Option<String> {
    // SAFETY: libc provides POSIX fcntl(2) with a variadic third argument for F_SETFL.
    unsafe extern "C" {
        fn fcntl(fd: i32, command: i32, ...) -> i32;
    }
    let (&program, args) = argv.split_first()?;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    if c_locale {
        cmd.env("LC_ALL", "C").env_remove("LANGUAGE");
    }
    let mut child = cmd.spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    // SAFETY: `pipe` owns a live open descriptor for this call, and `F_GETFL` takes no extra argument.
    let flags = unsafe { fcntl(pipe.as_raw_fd(), F_GETFL) };
    // SAFETY: `pipe` remains live and owned for this call, and `F_SETFL` takes an `i32` status-flag bitmask.
    let nonblocking = flags >= 0
        && unsafe { fcntl(pipe.as_raw_fd(), F_SETFL, flags | crate::oflags::O_NONBLOCK) } >= 0;
    if !nonblocking {
        let _ = crate::procsignal::signal_group(child.id() as i32, KILL_SIGNAL);
        drop(pipe);
        reap_or_detach(child);
        return None;
    }
    let started = Instant::now();
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    let finished = loop {
        let mut failed = false;
        loop {
            match pipe.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    out.extend_from_slice(&buf[..n]);
                    if out.len() > MAX_OUTPUT {
                        failed = true;
                        break;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    failed = true;
                    break;
                }
            }
        }
        if failed || cancel.load(Ordering::Relaxed) || started.elapsed() >= limit {
            break false;
        }
        if !crate::clip::own::owner_live(child.id()) {
            break true;
        }
        std::thread::sleep(POLL_STEP);
    };
    let _ = crate::procsignal::signal_group(child.id() as i32, KILL_SIGNAL);
    if !finished {
        drop(pipe);
        reap_or_detach(child);
        return None;
    }
    let status = reap_or_detach(child)?;
    if !status.success() {
        return None;
    }
    let remaining = (MAX_OUTPUT + 1).saturating_sub(out.len()) as u64;
    let _ = (&mut pipe).take(remaining).read_to_end(&mut out);
    (out.len() <= MAX_OUTPUT).then(|| String::from_utf8_lossy(&out).into_owned())
}
