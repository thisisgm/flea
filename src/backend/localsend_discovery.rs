use super::interfaces::local_ips;
use super::localsendtext::{could_not_start, not_discovered, peer, port_held, APP_OPEN_REASON};
use super::{cli, next_port, sending_to, DEFAULT_PORT};
use crate::backend::opsreq::OpMsg;
use flea::ui_logic_send_share::localsend::{APP_OPEN, FAILED, NO_PEERS};
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::net::IpAddr;
use std::sync::{mpsc::Sender, Mutex};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(4);
const SETTLE: Duration = Duration::from_millis(600);
const NO_DEVICES: &str = "no devices are answering on this network";
// Bound the memory and menu rows a noisy network can fill in one scan.
const MAX_PEERS: usize = 256;

#[derive(Debug)]
pub(super) struct Peers {
    pub devices: Vec<(IpAddr, String)>,
    pub code: &'static str,
    pub reason: String,
}

impl Peers {
    fn empty(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            devices: Vec::new(),
            code,
            reason: reason.into(),
        }
    }

    fn line(&self, id: usize) -> String {
        use crate::json::escape;
        let rows = self
            .devices
            .iter()
            .map(|(ip, name)| format!(r#"{{"name":"{}","address":"{ip}"}}"#, escape(name)))
            .collect::<Vec<_>>();
        format!(
            r#"{{"t":"localsendpeers","id":{id},"peers":[{}],"reason":"{}","code":"{}"}}"#,
            rows.join(","),
            escape(&self.reason),
            self.code,
        )
    }
}

pub(super) fn discover(
    program: &str,
    default_port: u16,
    local: &HashSet<IpAddr>,
    limit: Duration,
) -> Result<Peers, String> {
    let port = next_port(default_port, None)?;
    discover_from(program, default_port, port, local, limit)
}

pub(super) fn discover_from(
    program: &str,
    default_port: u16,
    mut port: u16,
    local: &HashSet<IpAddr>,
    limit: Duration,
) -> Result<Peers, String> {
    let sentinel = RandomState::new().hash_one((std::process::id(), Instant::now()));
    let mut args = sending_to(&format!("flea-discover-{sentinel:016x}"));
    // --text x gives headless send a payload so it discovers peers while looking for the sentinel alias.
    args.extend(["--text".into(), "x".into()]);
    let mut retried = false;
    loop {
        let mut child = cli(program, default_port, port, &args)?;
        let (mut found, mut started) = (HashMap::new(), false);
        let deadline = Instant::now() + limit;
        let mut settle = deadline;
        let exited = loop {
            let status = child.poll(|line| {
                // Sample input: Discovering destination alias "flea-discover-0123456789abcdef"...
                started |= line.starts_with("Discovering destination ");
                if let Some((name, ip)) = peer(line) {
                    started = true;
                    if !ip.is_loopback()
                        && !ip.is_unspecified()
                        && !local.contains(&ip)
                        && found.len() < MAX_PEERS
                        && found.insert(ip, name.to_owned()).is_none()
                    {
                        settle = Instant::now() + SETTLE;
                    }
                }
            })?;
            if status.is_some() || Instant::now() >= deadline.min(settle) {
                break status;
            }
        };
        if !found.is_empty() {
            let mut devices: Vec<_> = found.into_iter().collect();
            devices.sort_by_cached_key(|(ip, name)| (name.to_lowercase(), name.clone(), *ip));
            return Ok(Peers {
                devices,
                code: "",
                reason: String::new(),
            });
        }
        let error = child.error.as_deref();
        if error.is_some_and(port_held) {
            if retried {
                return Ok(Peers::empty(APP_OPEN, APP_OPEN_REASON));
            }
            port = next_port(default_port, Some(port))?;
            retried = true;
            continue;
        }
        if let Some(error) = error.filter(|error| !not_discovered(error)) {
            return Ok(Peers::empty(FAILED, could_not_start(error)));
        }
        if exited.is_some() && error.is_none() {
            return Ok(Peers::empty(
                FAILED,
                "LocalSend stopped before discovery finished.",
            ));
        }
        // An alternate port means the default was held, and peers may be unable to reply to it through the firewall.
        if port != default_port {
            return Ok(Peers::empty(APP_OPEN, APP_OPEN_REASON));
        }
        if !started && exited.is_none() {
            return Ok(Peers::empty(
                FAILED,
                "LocalSend discovery did not start in time.",
            ));
        }
        return Ok(Peers::empty(NO_PEERS, NO_DEVICES));
    }
}

type Reply = (usize, Sender<OpMsg>);
static DISCOVERY: Mutex<Vec<Reply>> = Mutex::new(Vec::new());

// Reply to all queued requests even if discovery unwinds before producing its result.
struct DiscoveryReply<'a> {
    pending: &'a Mutex<Vec<Reply>>,
    peers: Peers,
}

impl<'a> DiscoveryReply<'a> {
    fn new(pending: &'a Mutex<Vec<Reply>>) -> Self {
        Self {
            pending,
            peers: Peers::empty(FAILED, "LocalSend discovery stopped unexpectedly."),
        }
    }
}

impl Drop for DiscoveryReply<'_> {
    fn drop(&mut self) {
        let pending =
            std::mem::take(&mut *self.pending.lock().unwrap_or_else(|err| err.into_inner()));
        for (id, reply) in pending {
            let _ = reply.send(OpMsg::Meta {
                line: self.peers.line(id),
            });
        }
    }
}

pub(super) fn request(id: usize, reply: Sender<OpMsg>) {
    let mut pending = DISCOVERY.lock().unwrap_or_else(|err| err.into_inner());
    pending.push((id, reply));
    if pending.len() > 1 {
        return;
    }
    std::thread::spawn(|| {
        let mut reply = DiscoveryReply::new(&DISCOVERY);
        reply.peers = super::super::providers::localsend_command()
            .and_then(|program| {
                let local = local_ips()
                    .map_err(|err| format!("LocalSend could not read local addresses: {err}."))?;
                discover(&program, DEFAULT_PORT, &local, LIMIT)
            })
            .unwrap_or_else(|err| Peers::empty(FAILED, err));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::localsend::ephemeral;
    use crate::backend::testdir::TestDir;
    use crate::json::{field_str, field_usize};
    use std::sync::mpsc;

    #[test]
    fn binds_use_the_default_then_retry_once_on_a_race() {
        let dir = TestDir::new("localsend-bind-race");
        let cli = dir.script(
            "localsend-cli",
            r#"#!/bin/sh
log="$0.calls"
first=no
[ -s "$log" ] || first=yes
if [ "$1" = --port ]; then port="$2"; else port="$LOCALSEND_PORT"; fi
printf '%s\n' "$port" >> "$log"
if [ "$first" = yes ]; then
    if [ "$1" = --port ]; then
        printf '%s\n' 'Error: Destination alias was not discovered' >&2
        exit 1
    fi
    [ "$1" = send ] || exit 5
    printf '%s\n' 'Error: Address in use (os error 98)' >&2
    exit 1
fi
[ "$1" = --port ] || exit 6
printf '%s\n' 'D Device (192.0.2.7)'
exit 1
"#,
        );
        let calls = dir.join("localsend-cli.calls");
        for _ in 0..8 {
            std::fs::write(&calls, "").unwrap();
            let default_port = ephemeral(DEFAULT_PORT).unwrap();
            let result =
                discover(cli.to_str().unwrap(), default_port, &HashSet::new(), LIMIT).unwrap();
            let log = std::fs::read_to_string(&calls).unwrap();
            let ports: Vec<_> = log
                .lines()
                .map(|port| port.parse::<u16>().unwrap())
                .collect();
            // An unrelated socket can claim the port before discovery probes it.
            if matches!(ports.as_slice(), [port] if *port != 0 && *port != default_port)
                && result.code == APP_OPEN
            {
                continue;
            }
            assert_eq!(ports.len(), 2, "{result:?}, launches: {ports:?}");
            assert_eq!(ports[0], default_port);
            assert!(port_held("Address already in use (os error 98)"));
            assert_ne!(ports[1], 0);
            assert_ne!(ports[1], default_port);
            assert_eq!(
                result.devices,
                [("192.0.2.7".parse().unwrap(), "Device".into())]
            );
            return;
        }
        panic!("discovery started on an alternate port for all eight default ports");
    }

    #[test]
    fn discovery_reply_drains_poisoned_waiters_on_unwind() {
        let (first, first_rx) = mpsc::channel();
        let (second, second_rx) = mpsc::channel();
        let pending = Mutex::new(vec![(1, first), (2, second)]);

        let unwound = std::panic::catch_unwind(|| {
            let _reply = DiscoveryReply::new(&pending);
            let _guard = pending.lock().unwrap();
            panic!("discovery worker panicked");
        });

        assert!(unwound.is_err());
        assert!(pending.lock().unwrap_err().into_inner().is_empty());
        for (id, rx) in [(1, first_rx), (2, second_rx)] {
            let OpMsg::Meta { line } = rx.try_recv().expect("discovery failure reply") else {
                panic!("expected discovery metadata");
            };
            assert_eq!(field_str(&line, "t").as_deref(), Some("localsendpeers"));
            assert_eq!(field_usize(&line, "id"), Some(id));
            assert_eq!(field_str(&line, "code").as_deref(), Some("failed"));
            assert!(line.contains(r#""peers":[]"#));
            assert_eq!(
                field_str(&line, "reason").as_deref(),
                Some("LocalSend discovery stopped unexpectedly.")
            );
        }
    }
}
