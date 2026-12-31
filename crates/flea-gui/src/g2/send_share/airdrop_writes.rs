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

// The radio of a window that has gone, still locked until its queued writes finish and its runs exit.
pub(crate) struct LetGo {
    probe: Option<Probe>,
    dir: Option<std::path::PathBuf>,
    before: Option<async_channel::Receiver<()>>,
    writes: Vec<Write>,
    lock: Option<Lock>,
}

// Holds the radio lock until preceding queued writes complete and the reaper releases it after all runs exit.
pub(crate) struct Held {
    release_tx: Option<async_channel::Sender<()>>,
    direct: Option<(Option<std::path::PathBuf>, Lock)>,
}

fn is_pending(before: &Option<async_channel::Receiver<()>>) -> bool {
    before
        .as_ref()
        .is_some_and(|rx| matches!(rx.try_recv(), Err(async_channel::TryRecvError::Empty)))
}

fn finish_lock(dir: Option<std::path::PathBuf>, lock: Lock) {
    if let Some(dir) = dir {
        Write::Release(lock).run(&dir);
    } else {
        drop(lock);
    }
}

impl Shared {
    // A closing window's radio, carrying its queued state writes and prior I/O chain with its lock.
    pub(crate) fn let_go(&mut self) -> LetGo {
        let probe = Some(self.probe());
        let lock = self.lock.take();
        let (dir, writes) = self
            .writes()
            .map_or((self.dir.clone(), Vec::new()), |(dir, writes)| {
                (Some(dir), writes)
            });
        let before = if lock.is_some() || !writes.is_empty() {
            self.io.take()
        } else {
            None
        };
        LetGo {
            probe,
            dir,
            before,
            writes,
            lock,
        }
    }
}

impl LetGo {
    // Other windows read a stop asked of this owner as stopping, strictly after any queued state writes land.
    pub(crate) fn announced(mut self) -> Held {
        let probe = self.probe.take();
        let dir = self.dir.take();
        let before = self.before.take();
        let writes = std::mem::take(&mut self.writes);
        let lock = self.lock.take();
        if is_pending(&before) {
            let (release_tx, release_rx) = async_channel::bounded::<()>(1);
            let spawned = std::thread::Builder::new()
                .name("flea-airdrop-flush".into())
                .spawn(move || {
                    if let Some(before) = before {
                        let _ = before.recv_blocking();
                    }
                    if let Some(dir) = &dir {
                        for write in writes {
                            write.run(dir);
                        }
                    }
                    if lock.is_some()
                        && let Some(probe) = &probe
                    {
                        probe.ask_stop();
                    }
                    let _ = release_rx.recv_blocking();
                    if let Some(lock) = lock {
                        finish_lock(dir, lock);
                    }
                });
            if spawned.is_ok() {
                return Held {
                    release_tx: Some(release_tx),
                    direct: None,
                };
            }
            return Held {
                release_tx: None,
                direct: None,
            };
        }
        if let Some(dir) = &dir {
            for write in writes {
                write.run(dir);
            }
        }
        if lock.is_some()
            && let Some(probe) = &probe
        {
            probe.ask_stop();
        }
        Held {
            release_tx: None,
            direct: lock.map(|lock| (dir, lock)),
        }
    }
}

impl Drop for LetGo {
    fn drop(&mut self) {
        if self.lock.is_none() && self.writes.is_empty() {
            return;
        }
        let dir = self.dir.take();
        let before = self.before.take();
        let pending = is_pending(&before);
        let writes = std::mem::take(&mut self.writes);
        let lock = self.lock.take();
        let finish = move || {
            if let Some(before) = before {
                let _ = before.recv_blocking();
            }
            if let Some(dir) = &dir {
                for write in writes {
                    write.run(dir);
                }
            }
            if let Some(lock) = lock {
                finish_lock(dir, lock);
            }
        };
        if pending {
            let _ = std::thread::Builder::new()
                .name("flea-airdrop-flush".into())
                .spawn(finish);
        } else {
            finish();
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.release_tx.take());
        if let Some((dir, lock)) = self.direct.take() {
            finish_lock(dir, lock);
        }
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
