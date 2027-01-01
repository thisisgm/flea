use std::{
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

// DefaultClaim.qml readBusy/readAgain: a claim's fresh read waits for the outstanding About read.
static READ: Mutex<()> = Mutex::new(());
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const DOCK_PROBE_TIMEOUT: Duration = Duration::from_secs(2);

fn query_handler_before(mime: &str, deadline: Instant) -> String {
    if Instant::now() >= deadline {
        return String::new();
    }
    let mut command = Command::new("xdg-mime");
    command
        .args(["query", "default", mime])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    let Ok(child) = command.spawn() else {
        return String::new();
    };
    flea::child_output::capture(child, deadline, 64 * 1024, &mut [0; 4096])
        .ok()
        .filter(|(_, status)| status.success())
        .map(|(stdout, _)| String::from_utf8_lossy(&stdout).trim().into())
        .unwrap_or_default()
}

fn probe_handlers_locked() -> (String, String, bool) {
    let deadline = Instant::now() + READ_TIMEOUT;
    let directory = query_handler_before("inode/directory", deadline);
    let trash = query_handler_before("x-scheme-handler/trash", deadline);
    let dock_deadline = deadline.min(Instant::now() + DOCK_PROBE_TIMEOUT);
    let dock_unclaimed = flea::omarchydock::has_unclaimed_default_pin(dock_deadline);
    (directory, trash, dock_unclaimed)
}

pub(super) fn probe_handlers() -> (String, String, bool) {
    let _one = READ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    probe_handlers_locked()
}

pub(super) fn probe_handlers_if_current(
    latest: &Arc<AtomicU64>,
    generation: u64,
) -> Option<(String, String, bool)> {
    let _one = READ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if latest.load(Ordering::Acquire) != generation {
        return None;
    }
    Some(probe_handlers_locked())
}

#[cfg(test)]
pub(super) fn handlers() -> (String, String) {
    let (directory, trash, _) = probe_handlers();
    (directory, trash)
}

#[cfg(test)]
static THREADED_PROBES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(super) fn enable_threaded_probes() {
    THREADED_PROBES.store(true, Ordering::Release);
}

#[cfg(not(test))]
pub(super) async fn off_thread<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    Some(work())
}

#[cfg(test)]
pub(super) async fn off_thread<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    if !THREADED_PROBES.load(Ordering::Acquire) {
        return Some(work());
    }
    let (send, recv) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = send.send_blocking(work());
    });
    recv.recv().await.ok()
}

pub(super) fn packaged() -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&dirs))
        .any(|dir| {
            dir.join("applications")
                .join(crate::g2::settings_pages::claim::DESKTOP)
                .is_file()
        })
}
