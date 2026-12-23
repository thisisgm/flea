//! What a window changed in the machine's AirDrop state, written off its thread in the order it changed.
use super::{Lock, Probe, Radio, Seen, Shared, STATE, STOP};
use std::fs::File;
use std::io::Write as _;
use std::path::Path;

pub(super) fn state_body(
    token: &str,
    radio: Radio,
    card: &str,
    folder: &str,
    audience: Option<&str>,
) -> String {
    format!(
        "{token}\n{}\n{card}\n{}\n{folder}",
        word(radio),
        audience.unwrap_or_default()
    )
}

fn word(radio: Radio) -> &'static str {
    match radio {
        Radio::On => "on",
        Radio::Off => "stopping",
        Radio::Starting => "starting",
    }
}

// Sample input: "4242-1\non\nAX210\ncontacts\n/tmp/Inbox".
pub(super) fn read_state(dir: &Path) -> Option<Seen> {
    let body = std::fs::read_to_string(dir.join(STATE)).ok()?;
    let mut lines = body.splitn(5, '\n');
    let token = lines.next().filter(|token| !token.is_empty())?.to_string();
    let radio = match lines.next() {
        Some("on") => Radio::On,
        Some("stopping") => Radio::Off,
        _ => Radio::Starting,
    };
    let card = lines.next().unwrap_or_default().to_string();
    let audience = match lines.next() {
        Some("everyone") => Some("everyone"),
        Some("contacts") => Some("contacts"),
        _ => None,
    };
    let folder = lines.next().unwrap_or_default().to_string();
    Some(Seen {
        radio,
        stopping: radio == Radio::Off,
        card,
        audience,
        folder,
        owner_token: Some(token),
        stop: None,
    })
}

// A look took the lock, or found the shared directory unusable so the radio keeps to this window.
pub(crate) enum Claim {
    Lock(Lock),
    Local,
}

// The radio of a window that has gone, still locked until the runs that drive it exit.
pub(crate) struct LetGo {
    probe: Probe,
    lock: Option<Lock>,
}

impl Shared {
    // A closing window's radio, for the thread that waits its runs out.
    pub(crate) fn let_go(&mut self) -> LetGo {
        LetGo {
            probe: self.probe(),
            lock: self.lock.take(),
        }
    }
}

impl LetGo {
    // Other windows read a stop asked of this owner as stopping, not as a radio still on.
    pub(crate) fn announced(self) -> Option<Lock> {
        if self.lock.is_some() {
            self.probe.ask_stop();
        }
        self.lock
    }
}

// One change to the machine's state, carried to the background executor with all it needs.
pub(crate) enum Write {
    // The owner's token, radio and card; a new owner's first one clears a stop asked of an earlier owner.
    State { body: String, fresh: bool },
    // the CLI has exited, or an On did not use the lock its look took: the state goes first, then the lock.
    Release(Lock),
}

impl Write {
    pub(crate) fn run(self, dir: &Path) {
        let remove = |names: &[&str]| {
            for name in names {
                let _ = std::fs::remove_file(dir.join(name));
            }
        };
        match self {
            Write::State { body, fresh } => {
                if fresh {
                    remove(&[STOP]);
                }
                let temp = dir.join("airdrop.state.new");
                let written = File::create(&temp)
                    .and_then(|mut f| f.write_all(body.as_bytes()))
                    .and_then(|()| std::fs::rename(&temp, dir.join(STATE)));
                if let Err(error) = written {
                    eprintln!("flea: AirDrop could not share its state: {error}");
                }
            }
            Write::Release(lock) => {
                remove(&[STATE, STOP]);
                drop(lock);
            }
        }
    }
}

impl Drop for Shared {
    // A closing window has no chain left, so its last writes run on a thread of their own after the ones under way.
    fn drop(&mut self) {
        self.release();
        let Some((dir, writes)) = self.writes() else {
            return;
        };
        let before = self.io.take();
        std::thread::spawn(move || {
            if let Some(before) = before {
                let _ = before.recv_blocking();
            }
            writes.into_iter().for_each(|write| write.run(&dir));
        });
    }
}
