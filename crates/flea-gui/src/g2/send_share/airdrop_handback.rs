//! Runs the AirDrop radio, restores Wi-Fi after owly exits, and can finish after the window closes.
use flea::airdrop_wifi_io;
use flea::ui_logic_send_share::{airdrop_ask, airdrop_wifi};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::time::Duration;

pub const FLAG: &str = "--airdrop-radio";
pub(super) const OWLY_EXITED: &str = "flea: owly exited ";
const RECOVER: &str = "--airdrop-wifi-recover";
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
// A shell's status for a program that could not run.
const NOT_RUN: i32 = 127;
const SIGNAL_EXIT_BASE: i32 = 128;
// The card's id, kept for the next lease, which closes the card if it still shows.
const CARD_FILE: &str = "flea-airdrop-wifi-card";
// Receiving On asks the handback to leave its remaining Wi-Fi work to the replacement.
const SIGUSR1: i32 = 10;
const CARRY_FILE: &str = "flea-airdrop-wifi-carry";
const HANDBACK_LOCK: &str = "flea-airdrop-wifi-lock";
const WANT_FILE: &str = "flea-airdrop-wifi-want";
const CARRY_FRESH: Duration = Duration::from_secs(60);
#[path = "airdrop_recover.rs"]
mod recovery;
use recovery::{recover, recovery_error};

// owly's pid while it runs; a stop that comes before owly does waits in PENDING and ends the run before it starts.
static CHILD: AtomicI32 = AtomicI32::new(0);
static PENDING: AtomicI32 = AtomicI32::new(0);
static CUT: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
    fn kill(pid: i32, signum: i32) -> i32;
}

extern "C" fn on_signal(signum: i32) {
    let pid = CHILD.load(Ordering::SeqCst);
    if pid > 1 {
        // SAFETY: kill is async-signal-safe, and the pid is owly's, not yet reaped.
        unsafe { kill(pid, signum) };
    } else {
        PENDING.store(signum, Ordering::SeqCst);
    }
}

// A cut is the handback's own: owly never sees it.
extern "C" fn on_cut(_: i32) {
    CUT.store(true, Ordering::SeqCst);
}

// Wrap owly's radio only. Other backends manage their own Wi-Fi.
pub fn argv(exe: &str, body: &str, radio: Vec<String>) -> Vec<String> {
    if radio.get(1).map(String::as_str) != Some("radio") {
        return radio;
    }
    let mut all = vec![exe.into(), FLAG.into(), body.into(), "--".into()];
    all.extend(radio);
    all
}

// main's first look: the exit status when this process is a handback, None otherwise.
pub fn dispatch(words: &[String]) -> Option<i32> {
    dispatch_with(words, Path::new("/proc/self/exe"))
}

fn dispatch_with(words: &[String], exe: &Path) -> Option<i32> {
    match words {
        [flag, body, dash, radio @ ..] if flag == FLAG && dash == "--" && !radio.is_empty() => {
            Some(run(body, radio, exe))
        }
        [flag, body] if flag == RECOVER => {
            stop_signals();
            recover(body);
            Some(0)
        }
        [flag, ..] if flag == RECOVER => {
            let _ = writeln!(io::stderr(), "flea-gui: {RECOVER} takes BODY");
            Some(2)
        }
        [flag, ..] if flag == FLAG => {
            let _ = writeln!(
                std::io::stderr(),
                "flea-gui: {FLAG} takes BODY -- OWLY ARGS..."
            );
            Some(2)
        }
        _ => None,
    }
}

fn stop_signals() {
    for signum in [SIGTERM, SIGINT, SIGHUP] {
        // SAFETY: on_signal is an extern "C" fn(i32) doing only async-signal-safe work.
        unsafe { signal(signum, on_signal as *const () as usize) };
    }
}

fn run(body: &str, radio: &[String], exe: &Path) -> i32 {
    stop_signals();
    // SAFETY: on_cut is an extern "C" fn(i32) that only stores to an atomic.
    unsafe { signal(SIGUSR1, on_cut as *const () as usize) };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    // Keep starts and delayed restores serialized even after the window releases its radio lock.
    let locked = runtime.as_deref().and_then(|dir| {
        let _want =
            Want::mark(dir).inspect_err(|error| recovery_error("mark replacement waiting", error));
        handback_lock(dir)
            .inspect_err(|error| recovery_error("take handback lock", error))
            .ok()
    });
    let card = runtime.as_ref().map(|dir| dir.join(CARD_FILE));
    let carry = runtime
        .as_ref()
        .filter(|_| locked.is_some())
        .map(|dir| dir.join(CARRY_FILE));
    if let Some(card) = &card {
        close_card(card);
    }
    // A replacement owes the Wi-Fi from before the previous lease as well as any it finds up.
    let carried = carry.as_deref().map(take_carry).unwrap_or_default();
    let noted = airdrop_wifi::merge(carried, airdrop_wifi_io::note());
    let mut stderr = io::stderr();
    let (code, warned) = owly(radio, &mut stderr);
    let _ = writeln!(stderr, "{OWLY_EXITED}{code}");
    let give_back = airdrop_wifi::merge(noted, warned);
    let mut cut = || carry.is_some() && CUT.load(Ordering::SeqCst);
    let failed = airdrop_wifi_io::restore(&give_back, &mut cut);
    if failed.is_empty() {
        return code;
    }
    if let Some(carry) = carry.as_deref().filter(|_| cut()) {
        let owed: Vec<_> = failed.into_iter().map(|(c, _)| c).collect();
        if leave_carry(carry, &owed, body, exe).is_ok() {
            return code;
        }
        finish_restore(&owed, body, card.as_deref());
    } else {
        show_card(body, card.as_deref());
    }
    code
}

fn handback_lock(runtime: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(runtime.join(HANDBACK_LOCK))?;
    file.lock()?;
    Ok(file)
}

// The lock lasts as long as the waiter. Keep the inode for subsequent waiters.
struct Want {
    _lock: File,
}

impl Want {
    fn mark(runtime: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(runtime.join(WANT_FILE))?;
        file.lock_shared()?;
        Ok(Self { _lock: file })
    }
}

// Read once under the handback lock, held by either the replacement or the recovery process.
fn take_carry(path: &Path) -> Vec<airdrop_wifi::Connection> {
    let Ok(mut ticket) = File::open(path).inspect_err(|error| carry_error(path, "open", error))
    else {
        return Vec::new();
    };
    let carried = read_carry(path, &mut ticket);
    if let Err(error) = fs::remove_file(path) {
        carry_error(path, "unlink", &error);
    }
    carried
}

fn carry_error(path: &Path, step: &str, error: &io::Error) {
    if error.kind() != io::ErrorKind::NotFound {
        recovery_error(&format!("{step} carry {}", path.display()), error);
    }
}

fn read_carry(path: &Path, ticket: &mut File) -> Vec<airdrop_wifi::Connection> {
    let age = ticket
        .metadata()
        .and_then(|meta| meta.modified())
        .and_then(|modified| modified.elapsed().map_err(io::Error::other));
    let Ok(age) = age.inspect_err(|error| carry_error(path, "stat", error)) else {
        return Vec::new();
    };
    let mut text = String::new();
    let carried = ticket
        .read_to_string(&mut text)
        .inspect_err(|error| carry_error(path, "read", error))
        .ok()
        .map(|_| airdrop_wifi::carried(&text));
    if age >= CARRY_FRESH {
        let count = carried.as_ref().map_or_else(
            || "unknown".to_string(),
            |connections| connections.len().to_string(),
        );
        recovery_error(
            &format!("discard stale carry {}", path.display()),
            format_args!(
                "{} seconds old, dropping {count} connection(s)",
                age.as_secs()
            ),
        );
        return Vec::new();
    }
    carried.unwrap_or_default()
}

fn write_carry(path: &Path, owed: &[airdrop_wifi::Connection]) -> io::Result<File> {
    let mut ticket = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(error) = ticket.write_all(airdrop_wifi::carry_text(owed).as_bytes()) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(ticket)
}

// The recovery process holds this inode alive, so it can distinguish its carry from any later lease's.
fn leave_carry(
    path: &Path,
    owed: &[airdrop_wifi::Connection],
    body: &str,
    exe: &Path,
) -> io::Result<()> {
    let ticket = write_carry(path, owed)?;
    let started = Command::new(exe)
        .args([RECOVER, body])
        .process_group(0)
        .stdin(Stdio::from(ticket))
        .stderr(Stdio::null())
        .spawn();
    if started.is_err() {
        let _ = fs::remove_file(path);
    }
    started.map(|_| ())
}

fn finish_restore(owed: &[airdrop_wifi::Connection], body: &str, card: Option<&Path>) {
    if !airdrop_wifi_io::restore(owed, &mut || false).is_empty() {
        show_card(body, card);
    }
}

// owly's exit status, a signal's as a shell gives it, and the connections owly's own warning said it left down.
fn owly(radio: &[String], stderr_out: &mut impl Write) -> (i32, Vec<airdrop_wifi::Connection>) {
    let pending = PENDING.swap(0, Ordering::SeqCst);
    if pending != 0 {
        return (SIGNAL_EXIT_BASE + pending, Vec::new());
    }
    let spawned = Command::new(&radio[0])
        .args(&radio[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(error) => {
            // Said like owly's own error line, so the window names the program and why.
            let _ = writeln!(stderr_out, "owly: {}: {error}", radio[0]);
            return (NOT_RUN, Vec::new());
        }
    };
    let pid = i32::try_from(child.id()).unwrap_or(0);
    CHILD.store(pid, Ordering::SeqCst);
    let pending = PENDING.swap(0, Ordering::SeqCst);
    if pending != 0 && pid > 1 {
        // SAFETY: the pid is owly's, just spawned and not yet reaped.
        unsafe { kill(pid, pending) };
    }
    let mut warned = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        // Each line goes on to the window; a window gone takes the line, never owly's run or the handback.
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            warned.extend(airdrop_wifi::warned(&line));
            let _ = writeln!(stderr_out, "{line}");
        }
    }
    // owly closed stderr on its way out; once reaped its pid may name another process, so no stop goes to it after.
    CHILD.store(0, Ordering::SeqCst);
    let code = match child.wait() {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| SIGNAL_EXIT_BASE + status.signal().unwrap_or(0)),
        Err(_) => NOT_RUN,
    };
    (code, warned)
}

// Sample input from the card file: "42\n".
fn close_card(card: &Path) {
    let id = std::fs::read_to_string(card).ok();
    let _ = std::fs::remove_file(card);
    if let Some(id) = id.and_then(|text| text.trim().parse::<u32>().ok()) {
        let _ = airdrop_wifi_io::call(&airdrop_ask::close_argv(id));
    }
}

// Sample input from notify-send stdout: "42\n".
fn show_card(body: &str, card: Option<&Path>) {
    let shown = airdrop_wifi_io::call(&airdrop_wifi::lost_argv(body));
    let id = shown
        .filter(|ran| ran.code == 0)
        .and_then(|ran| ran.stdout.trim().parse::<u32>().ok());
    if let (Some(id), Some(card)) = (id, card) {
        if let Err(error) = save_card_id(card, id) {
            recovery_error("save card ID", error);
        }
    }
}

fn save_card_id(card: &Path, id: u32) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = card.with_file_name(format!(".{CARD_FILE}.{}.{serial}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let saved = writeln!(file, "{id}").and_then(|()| fs::rename(&temp, card));
    if saved.is_err() {
        let _ = fs::remove_file(&temp);
    }
    saved
}

#[cfg(test)]
#[path = "airdrop_handback_tests.rs"]
mod tests;
