//! Runs the AirDrop radio, restores Wi-Fi after owly exits, and can finish after the window closes.
use flea::ui_logic_send_share::{airdrop_ask, airdrop_wifi};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::Duration;

pub const FLAG: &str = "--airdrop-radio";
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
// A shell's status for a program that could not run.
const NOT_RUN: i32 = 127;
// The card's id, kept for the next lease, which closes the card if it still shows.
const CARD_FILE: &str = "flea-airdrop-wifi-card";
// Flea sends SIGUSR1 when Receiving goes On during the give-back; the Wi-Fi still owed goes to the next lease in CARRY_FILE.
const SIGUSR1: i32 = 10;
const CARRY_FILE: &str = "flea-airdrop-wifi-carry";
// The next lease starts as soon as this run exits; a carry older than this belonged to a lease that never started.
const CARRY_FRESH: Duration = Duration::from_secs(60);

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
    match words {
        [flag, body, dash, radio @ ..] if flag == FLAG && dash == "--" && !radio.is_empty() => {
            Some(run(body, radio))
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

fn run(body: &str, radio: &[String]) -> i32 {
    for signum in [SIGTERM, SIGINT, SIGHUP] {
        // SAFETY: on_signal is an extern "C" fn(i32) doing only async-signal-safe work.
        unsafe { signal(signum, on_signal as *const () as usize) };
    }
    // SAFETY: on_cut is an extern "C" fn(i32) that only stores to an atomic.
    unsafe { signal(SIGUSR1, on_cut as *const () as usize) };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let card = runtime.as_ref().map(|dir| dir.join(CARD_FILE));
    let carry = runtime.as_ref().map(|dir| dir.join(CARRY_FILE));
    if let Some(card) = &card {
        close_card(card);
    }
    // A lease that cut the last give-back short owes the Wi-Fi from before that lease, not the down state it finds.
    let carried = carry.as_deref().map(take_carry).unwrap_or_default();
    let noted = airdrop_wifi::merge(carried, airdrop_wifi::note());
    let (code, warned) = owly(radio);
    let give_back = airdrop_wifi::merge(noted, warned);
    let failed = airdrop_wifi::restore(&give_back, &mut || CUT.load(Ordering::SeqCst));
    if CUT.load(Ordering::SeqCst) {
        let owed: Vec<_> = failed
            .into_iter()
            .map(|(connection, _)| connection)
            .collect();
        if let Some(carry) = carry.as_ref().filter(|_| !owed.is_empty()) {
            let _ = std::fs::write(carry, airdrop_wifi::carry_text(&owed));
        }
    } else if !failed.is_empty() {
        show_card(body, card.as_deref());
    }
    code
}

// What the cut-short give-back before this lease still owed, read once; a file older than CARRY_FRESH is dropped.
fn take_carry(path: &Path) -> Vec<airdrop_wifi::Connection> {
    let fresh = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age < CARRY_FRESH);
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let _ = std::fs::remove_file(path);
    if fresh {
        airdrop_wifi::carried(&text)
    } else {
        Vec::new()
    }
}

// owly's exit status, a signal's as a shell gives it, and the connections owly's own warning said it left down.
pub(super) fn owly(radio: &[String]) -> (i32, Vec<airdrop_wifi::Connection>) {
    let pending = PENDING.swap(0, Ordering::SeqCst);
    if pending != 0 {
        return (128 + pending, Vec::new());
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
            let _ = writeln!(std::io::stderr(), "owly: {}: {error}", radio[0]);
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
            let _ = writeln!(std::io::stderr(), "{line}");
        }
    }
    // owly closed stderr on its way out; once reaped its pid may name another process, so no stop goes to it after.
    CHILD.store(0, Ordering::SeqCst);
    let code = match child.wait() {
        Ok(status) => status
            .code()
            .unwrap_or_else(|| 128 + status.signal().unwrap_or(0)),
        Err(_) => NOT_RUN,
    };
    (code, warned)
}

fn close_card(card: &Path) {
    let id = std::fs::read_to_string(card).ok();
    let _ = std::fs::remove_file(card);
    if let Some(id) = id.and_then(|text| text.trim().parse::<u32>().ok()) {
        let _ = airdrop_wifi::call(&airdrop_ask::close_argv(id));
    }
}

fn show_card(body: &str, card: Option<&Path>) {
    let shown = airdrop_wifi::call(&airdrop_wifi::lost_argv(body));
    let id = shown
        .filter(|ran| ran.code == 0)
        .and_then(|ran| ran.stdout.trim().parse::<u32>().ok());
    if let (Some(id), Some(card)) = (id, card) {
        let _ = std::fs::write(card, format!("{id}\n"));
    }
}

#[cfg(test)]
#[path = "airdrop_handback_tests.rs"]
mod tests;
