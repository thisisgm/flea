//! Restores the NetworkManager Wi-Fi connections active before an AirDrop lease using the user's secret agent.
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

// nmcli waits this long for one activation, and coreutils timeout ends a call that hangs past it.
const UP_WAIT_SECS: u64 = 10;
const CALL_SLACK_SECS: u64 = 5;
const CALL_SECS: u64 = UP_WAIT_SECS + CALL_SLACK_SECS;
// A connection NetworkManager is still activating gets this many polls a second apart before Flea brings it up.
const SETTLE_POLLS: u32 = 15;
const POLL: Duration = Duration::from_secs(1);
pub const TRIES: u32 = 3;
const BETWEEN_TRIES: Duration = Duration::from_secs(2);
const WIFI: &str = "802-11-wireless";
// The notification that says Wi-Fi stayed down stays 30 s, then lives in Omarchy's history.
const CARD_MS: u64 = 30_000;
const CARD_CALL_SECS: u64 = 10;
pub const CUT_SHORT: &str = "a replacement lease was requested";

// One Wi-Fi connection NetworkManager had up, on the device it was up on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub uuid: String,
    pub device: String,
}

// What one bounded nmcli call ended in; None when it could not run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Activated,
    // NetworkManager is still bringing it up, or taking it down.
    Busy,
}

fn bounded(argv: &[&str]) -> Vec<String> {
    let mut all = vec![
        "timeout".into(),
        "--signal=KILL".into(),
        CALL_SECS.to_string(),
        "nmcli".into(),
    ];
    all.extend(argv.iter().map(|arg| (*arg).to_string()));
    all
}

pub fn active_argv() -> Vec<String> {
    bounded(&[
        "-t",
        "-f",
        "UUID,TYPE,DEVICE,STATE",
        "connection",
        "show",
        "--active",
    ])
}

pub fn up_argv(connection: &Connection) -> Vec<String> {
    let wait = UP_WAIT_SECS.to_string();
    let (uuid, device) = (connection.uuid.as_str(), connection.device.as_str());
    bounded(&[
        "-w",
        &wait,
        "connection",
        "up",
        "uuid",
        uuid,
        "ifname",
        device,
    ])
}

// Sample input: `8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10:802-11-wireless:wlp3s0:activated`; none of these fields holds a colon.
pub fn parse_active(text: &str) -> Vec<(Connection, State)> {
    text.lines()
        .filter_map(|line| {
            let [uuid, kind, device, state] = line.trim().split(':').collect::<Vec<_>>()[..] else {
                return None;
            };
            let state = if state == "activated" {
                State::Activated
            } else {
                State::Busy
            };
            (kind == WIFI && !uuid.is_empty() && !device.is_empty()).then(|| {
                let connection = Connection {
                    uuid: uuid.into(),
                    device: device.into(),
                };
                (connection, state)
            })
        })
        .collect()
}

// nmcli's last line on stderr, or its exit code when it said nothing; English diagnostic data for the log.
// Sample input: "Error: Connection activation failed: Secrets were required, but not provided.\n" with code 4.
pub fn reason(ran: Option<&Ran>) -> String {
    let Some(ran) = ran else {
        return "nmcli did not run".into();
    };
    ran.stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .map_or_else(|| format!("nmcli exited {}", ran.code), str::to_string)
}

fn active(run: &mut dyn FnMut(&[String]) -> Option<Ran>) -> Vec<(Connection, State)> {
    match run(&active_argv()) {
        Some(ran) if ran.code == 0 => parse_active(&ran.stdout),
        _ => Vec::new(),
    }
}

// Sample input: `WARN owly::wifi: 8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10 didn't come back up on wlp3s0`.
pub fn warned(line: &str) -> Option<Connection> {
    let mut plain = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // A colour code runs from ESC to its final letter.
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            plain.push(c);
        }
    }
    let (head, tail) = plain.split_once("owly::wifi:")?;
    if !head.contains("WARN") {
        return None;
    }
    let (uuid, device) = tail.trim().split_once(" didn't come back up on ")?;
    let (uuid, device) = (uuid.trim(), device.trim());
    let one_word = |word: &str| !word.is_empty() && !word.contains(char::is_whitespace);
    (one_word(uuid) && one_word(device)).then(|| Connection {
        uuid: uuid.into(),
        device: device.into(),
    })
}

// One desktop notification in the AirDrop ask's app and summary, normal urgency, no action; its id comes back on stdout.
pub fn lost_argv(body: &str) -> Vec<String> {
    vec![
        "timeout".into(),
        "--signal=KILL".into(),
        CARD_CALL_SECS.to_string(),
        "notify-send".into(),
        "--app-name=Flea".into(),
        "--urgency=normal".into(),
        format!("--expire-time={CARD_MS}"),
        "--icon=com.thisisgm.flea".into(),
        "--print-id".into(),
        "--".into(),
        "AirDrop".into(),
        body.into(),
    ]
}

// Every try goes to stdout, which the handback points at Flea's own stderr; a closed stdout loses the line, never the run.
fn log(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

// The Wi-Fi connections up before the lease; none without NetworkManager, so nothing is given back later.
pub fn note_with(run: &mut dyn FnMut(&[String]) -> Option<Ran>) -> Vec<Connection> {
    active(run)
        .into_iter()
        .filter(|(_, state)| *state == State::Activated)
        .map(|(connection, _)| connection)
        .collect()
}

// Every noted connection back up, else the ones that stayed down with nmcli's last reason, each try logged.
pub fn restore_with(
    noted: &[Connection],
    run: &mut dyn FnMut(&[String]) -> Option<Ran>,
    sleep: &mut dyn FnMut(Duration),
) -> Vec<(Connection, String)> {
    restore_until(noted, run, sleep, &mut || false)
}

// If cut, return the outstanding connections for a replacement or delayed restore.
pub fn restore_until(
    noted: &[Connection],
    run: &mut dyn FnMut(&[String]) -> Option<Ran>,
    sleep: &mut dyn FnMut(Duration),
    cut: &mut dyn FnMut() -> bool,
) -> Vec<(Connection, String)> {
    let handed_on = |left: &[Connection]| {
        log("flea: AirDrop deferred its remaining Wi-Fi retries for a replacement lease");
        let why = |c: &Connection| (c.clone(), CUT_SHORT.to_string());
        left.iter().map(why).collect::<Vec<_>>()
    };
    let mut left = noted.to_vec();
    for poll in 0..=SETTLE_POLLS {
        if left.is_empty() {
            return Vec::new();
        }
        if cut() {
            return handed_on(&left);
        }
        let now = active(run);
        left.retain(|c| !now.contains(&(c.clone(), State::Activated)));
        // One still activating may yet come up by itself; one that is gone will not.
        let busy = left.iter().any(|c| now.contains(&(c.clone(), State::Busy)));
        if !busy || poll == SETTLE_POLLS {
            break;
        }
        sleep(POLL);
    }
    let mut failed = Vec::new();
    for (at, connection) in left.iter().enumerate() {
        let (uuid, device) = (&connection.uuid, &connection.device);
        let mut why = None;
        for try_n in 1..=TRIES {
            if cut() {
                failed.extend(handed_on(&left[at..]));
                return failed;
            }
            let ran = run(&up_argv(connection));
            if ran.as_ref().is_some_and(|ran| ran.code == 0) {
                log(&format!(
                    "flea: AirDrop brought Wi-Fi {uuid} back up on {device}"
                ));
                why = None;
                break;
            }
            let said = reason(ran.as_ref());
            log(&format!(
                "flea: AirDrop could not bring Wi-Fi {uuid} back up on {device} (try {try_n} of {TRIES}): {said}"
            ));
            why = Some(said);
            if try_n < TRIES {
                sleep(BETWEEN_TRIES);
            }
        }
        if let Some(why) = why {
            failed.push((connection.clone(), why));
        }
    }
    failed
}

// The carry file: one `<uuid> <device>` line per connection a cut-short give-back still owed.
pub fn carry_text(connections: &[Connection]) -> String {
    let line = |c: &Connection| format!("{} {}\n", c.uuid, c.device);
    connections.iter().map(line).collect()
}

// Sample input: "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10 wlp3s0\n"; a line without both words is skipped.
pub fn carried(text: &str) -> Vec<Connection> {
    let one = |line: &str| {
        let (uuid, device) = line.trim().split_once(' ')?;
        let one_word = |word: &str| !word.is_empty() && !word.contains(char::is_whitespace);
        (one_word(uuid) && one_word(device)).then(|| Connection {
            uuid: uuid.into(),
            device: device.into(),
        })
    };
    text.lines().filter_map(one).collect()
}

// What a lease gives back: the state before the first lease of a cut-short chain, then what this lease found up.
pub fn merge(first: Vec<Connection>, then: Vec<Connection>) -> Vec<Connection> {
    let mut all = first;
    for connection in then {
        if !all.contains(&connection) {
            all.push(connection);
        }
    }
    all
}

// One call with no input, waited for; None when it could not start.
pub fn call(argv: &[String]) -> Option<Ran> {
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .env("LC_ALL", "C.UTF-8")
        .env_remove("LANGUAGE")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    Some(Ran {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

pub fn note() -> Vec<Connection> {
    note_with(&mut call)
}

pub fn restore(noted: &[Connection], cut: &mut dyn FnMut() -> bool) -> Vec<(Connection, String)> {
    restore_until(noted, &mut call, &mut std::thread::sleep, cut)
}

#[cfg(test)]
#[path = "airdrop_wifi_tests.rs"]
mod tests;
