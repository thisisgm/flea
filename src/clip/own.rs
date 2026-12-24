// flea --clip-own: the detached owner behind one copy; it prints ready, then serves sends until cancelled.
use super::control;
use super::format;
use super::owner;
use super::wire::Conn;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::raw::{c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::time::Duration;

unsafe extern "C" {
    fn waitid(kind: c_int, id: u32, info: *mut c_void, options: c_int) -> c_int;
    fn setsid() -> c_int;
}

const SIGTERM: c_int = 15;
const WNOHANG: c_int = 1;

// A mapped pid is alive or unreaped: the waiter removes it under this lock before reaping.
static OWNERS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, u32>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

fn owners() -> &'static std::sync::Mutex<HashMap<String, u32>> {
    &OWNERS
}

fn remember(token: &str, pid: u32) {
    owners()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(token.to_string(), pid);
}

fn forget(token: &str, pid: u32) {
    let mut owners = owners().lock().unwrap_or_else(|e| e.into_inner());
    if owners.get(token) == Some(&pid) {
        owners.remove(token);
    }
}

// Kills the owner this process started for the token; a stale or foreign token answers false and signals nothing.
pub fn withdraw(token: &str) -> bool {
    let mut owned = owners().lock().unwrap_or_else(|e| e.into_inner());
    let Some(&pid) = owned.get(token) else {
        return false;
    };
    // The lock keeps the pid unreaped while checking its exit and signalling only a live owner.
    if !owner_live(pid) {
        return false;
    }
    if crate::procsignal::signal_process(pid as c_int, SIGTERM).is_err() {
        owned.remove(token);
        return false;
    }
    true
}

// stdin is a pipe the parent writes, yet no read runs past this cap.
const STDIN_CHUNK: usize = 64 * 1024;
const STDIN_CAP: u64 = 64 * 1024 * 1024;

fn raw_path_text(bytes: &[u8]) -> String {
    flea::bytename::path_text(Path::new(OsStr::from_bytes(bytes))).into_owned()
}

// One NUL-separated path list off stdin; the CLI's set shape without its operation word.
pub fn nul_paths(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut parts: Vec<&[u8]> = bytes.split(|b| *b == 0).collect();
    if parts.last() == Some(&b"".as_slice()) {
        parts.pop();
    }
    Ok(parts.into_iter().map(raw_path_text).collect())
}

pub fn read_capped_stdin() -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut out = Vec::new();
    let mut stdin = std::io::stdin().lock();
    let mut chunk = [0u8; STDIN_CHUNK];
    loop {
        match stdin.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                out.extend_from_slice(&chunk[..n]);
                if out.len() as u64 > STDIN_CAP {
                    return Err(
                        "the selection is too large for the clipboard (64 MiB at most)".to_string(),
                    );
                }
            }
            Err(e) => return Err(format!("the clipboard paths could not be read ({})", e)),
        }
    }
}

pub fn run() -> i32 {
    match run_inner() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("flea: {}", e);
            2
        }
    }
}

fn run_inner() -> Result<(), String> {
    let payload = read_capped_stdin()?;
    let (op, token, paths) = split_payload(&payload)?;
    if super::use_x11(None) {
        return super::x11::run_owner(&op, &paths, &token);
    }
    let mut conn = Conn::connect()?;
    control::handshake(&mut conn)?;
    let mut owner = owner::own_on(conn, &op, &paths, &token)?;
    announce_ready()?;
    owner::serve_owner(&mut owner)?;
    Ok(())
}

pub(super) fn announce_ready() -> Result<(), String> {
    use std::io::Write;
    println!("ready");
    std::io::stdout()
        .flush()
        .map_err(|e| format!("the ready line could not be written ({})", e))?;
    // From here no pipe of the parent is held open, as wl-copy leaves none either.
    owner::detach_stdio();
    Ok(())
}

// File paths travel as raw OS bytes so a non-UTF-8 name carries no embedded NUL across the pipe.
fn build_payload(op: &str, token: &str, paths: &[String]) -> Result<Vec<u8>, String> {
    let mut payload = format!("{}\0{}\0", op, token).into_bytes();
    for p in paths {
        if op == "text" {
            if p.as_bytes().contains(&0) {
                return Err("the text clipboard needs one NUL-free value".to_string());
            }
            payload.extend_from_slice(p.as_bytes());
        } else {
            let raw = flea::bytename::text_path(p);
            let bytes = raw.as_os_str().as_bytes();
            if bytes.contains(&0) {
                return Err(format!("{} holds a NUL byte", p));
            }
            payload.extend_from_slice(bytes);
        }
        payload.push(0);
    }
    Ok(payload)
}

// Sample input: "copy\0ab12...(32 hex)\0/tmp/a\0/tmp/b\0" gives ("copy", the token, ["/tmp/a", "/tmp/b"]).
// File paths travel as raw OS bytes and are lifted back into Flea's exact text here.
fn split_payload(payload: &[u8]) -> Result<(String, String, Vec<String>), String> {
    let mut parts: Vec<&[u8]> = payload.split(|b| *b == 0).collect();
    if parts.last() == Some(&b"".as_slice()) {
        parts.pop();
    }
    let [op, token, paths @ ..] = parts.as_slice() else {
        return Err("the clipboard payload names no operation".to_string());
    };
    let op =
        std::str::from_utf8(op).map_err(|_| "the clipboard operation is not text".to_string())?;
    if op != "text" && !format::is_op(op) {
        return Err("the clipboard operation is copy or cut".to_string());
    }
    let token =
        std::str::from_utf8(token).map_err(|_| "the clipboard token is not text".to_string())?;
    if !format::is_token(token) {
        return Err("the clipboard token is 32 hex chars".to_string());
    }
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        if op == "text" {
            out.push(
                std::str::from_utf8(p)
                    .map_err(|_| "a clipboard path is not text".to_string())?
                    .to_string(),
            );
        } else {
            out.push(raw_path_text(p));
        }
    }
    format::check_selection(op, &out)?;
    Ok((op.to_string(), token.to_string(), out))
}

// One copy's owner, detached into its own session; the copy outlives the window that made it.
pub fn spawn_owner(op: &str, paths: &[String]) -> Result<String, String> {
    format::check_selection(op, paths)?;
    let exe = std::env::current_exe()
        .map_err(|e| format!("the clipboard owner could not start ({})", e))?;
    spawn_owner_with(&exe, op, paths, |rx| rx.recv_timeout(OWNER_READY_WAIT))
}

const OWNER_READY_WAIT: Duration = Duration::from_secs(2);
// The owner's first stdout line: whether the read finished, and what it held.
type Ready = (bool, String);

// The program and the ready wait are parameters so a test starts a real child and ends its wait at once.
pub(crate) fn spawn_owner_with(
    exe: &std::path::Path,
    op: &str,
    paths: &[String],
    ready: impl FnOnce(
        &std::sync::mpsc::Receiver<Ready>,
    ) -> Result<Ready, std::sync::mpsc::RecvTimeoutError>,
) -> Result<String, String> {
    let token = format::make_token()?;
    let payload = build_payload(op, &token, paths)?;
    let mut child = unsafe {
        crate::backend::locale::command(exe)
            .arg("--clip-own")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .pre_exec(|| {
                if setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            })
            .spawn()
    }
    .map_err(|e| format!("the clipboard owner could not start ({})", e))?;
    // Every exit after a spawn kills then reaps the child once, so no path leaves a zombie.
    let abandon = |mut child: std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    use std::io::Write;
    let mut stdin = match child.stdin.take() {
        Some(stdin) => stdin,
        None => {
            abandon(child);
            return Err("the clipboard owner could not start (no stdin)".to_string());
        }
    };
    if stdin.write_all(&payload).is_err() {
        abandon(child);
        return Err("the clipboard owner could not start (no payload)".to_string());
    }
    drop(stdin);
    let stdout = match child.stdout.take() {
        Some(stdout) => stdout,
        None => {
            abandon(child);
            return Err("the clipboard owner could not start (no stdout)".to_string());
        }
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut line = String::new();
        let done = std::io::BufReader::new(stdout).read_line(&mut line).is_ok();
        let _ = tx.send((done, line));
    });
    match ready(&rx) {
        Ok((true, line)) if line.trim_end() == "ready" => {}
        _ => {
            let stderr = child.stderr.take();
            abandon(child);
            let error = stderr.and_then(|stderr| {
                use std::io::BufRead;
                let mut line = String::new();
                std::io::BufReader::new(stderr).read_line(&mut line).ok()?;
                // Sample input: "flea: this compositor does not offer clipboard access\n".
                let line = line.trim_end();
                let error = line.strip_prefix("flea: ").unwrap_or(line);
                (!error.is_empty()).then(|| error.to_string())
            });
            return Err(error.unwrap_or_else(|| "the clipboard owner did not answer".to_string()));
        }
    }
    start_reaper(child, token.clone());
    Ok(token)
}

// A thread reaps the owner after it runs until replaced, so the caller never waits on it.
pub(crate) fn start_reaper(
    child: std::process::Child,
    token: String,
) -> std::thread::JoinHandle<()> {
    remember(&token, child.id());
    std::thread::spawn(move || reap_owner(child, &token, || {}))
}

// waitid with WNOWAIT sees an exit without reaping it, so the pid stays unrecyclable until forget.
const P_PID: c_int = 1;
const WEXITED: c_int = 4;
const WNOWAIT: c_int = 0x01000000;
const EINTR: i32 = 4;
const SIGINFO_WORDS: usize = 16;

pub(crate) fn owner_live(pid: u32) -> bool {
    loop {
        let mut info = [0u64; SIGINFO_WORDS];
        let result = unsafe {
            waitid(
                P_PID,
                pid,
                info.as_mut_ptr().cast(),
                WEXITED | WNOHANG | WNOWAIT,
            )
        };
        if result == 0 {
            // Linux clears si_signo at the start of siginfo when no exit is available.
            return info[0] == 0;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return false;
        }
    }
}

pub(crate) fn wait_for_exit(pid: u32) {
    let mut info = [0u64; SIGINFO_WORDS];
    loop {
        if unsafe { waitid(P_PID, pid, info.as_mut_ptr().cast(), WEXITED | WNOWAIT) } == 0 {
            return;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return;
        }
    }
}

fn reap_owner(mut child: std::process::Child, token: &str, after_exit: impl FnOnce()) {
    let pid = child.id();
    wait_for_exit(pid);
    after_exit();
    forget(token, pid);
    let _ = child.wait();
}

#[cfg(test)]
#[path = "own_tests.rs"]
mod tests;
