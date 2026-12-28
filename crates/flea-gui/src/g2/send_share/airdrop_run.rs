//! The window's AirDrop CLI runs as host processes: doctor, radio, receiver and browse, and the look a second while the radio is up.
use super::airdrop::Proc;
use super::airdrop_shared::Seen;
use super::join::now_ms;
use crate::state::Shell;
use flea::ui_logic_send_share::{airdrop as cli, airdrop_ask};
use gpui::{Context, Window};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

// All a query may print: a few records, each within the CLI's own limit.
const OUTPUT_LIMIT: usize = 4 * cli::EVENT_LIMIT;
// How often a window looks at the machine's radio while it is up.
const WATCH: Duration = Duration::from_secs(1);

// A query answers in moments; stopping a receiver waits for its radio, which the CLI bounds itself.
const QUERY: Duration = Duration::from_secs(30);

pub(super) fn capture(argv: &[String]) -> std::io::Result<(i32, String)> {
    capture_within(argv, QUERY)
}

fn capture_within(argv: &[String], within: Duration) -> std::io::Result<(i32, String)> {
    let deadline = std::time::Instant::now() + within;
    let mut cmd = Command::new(flea::bytename::text_name(&argv[0]));
    cmd.args(flea::bytename::args(&argv[1..]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let output = flea::child_output::capture_output(child, deadline, [OUTPUT_LIMIT, 0])?;
    let mut answer = String::new();
    cli::lines(output.stdout.as_slice(), cli::EVENT_LIMIT, |line| {
        answer.clear();
        answer.push_str(line);
    });
    Ok((output.status.code().unwrap_or(-1), answer))
}

impl Shell {
    pub(super) fn airdrop_doctor(
        &mut self,
        side: usize,
        generation: u64,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let program = argv[0].clone();
        cx.spawn_in(window, async move |this, cx| {
            let (code, stdout) = cx
                .background_executor()
                .spawn(async move { capture(&argv) })
                .await
                .unwrap_or_else(|error| {
                    eprintln!("flea: AirDrop could not run {program} doctor: {error}");
                    (-1, String::new())
                });
            let _ = this.update_in(cx, |shell, window, cx| {
                let acts =
                    shell
                        .menu
                        .providers
                        .airdrop
                        .doctor_done(generation, code, &stdout, now_ms());
                shell.airdrop_acts(side, acts, window, cx);
            });
        })
        .detach();
    }

    // Radio, browse and receive stream events off the window thread.
    pub(super) fn airdrop_start(
        &mut self,
        side: usize,
        proc: Proc,
        generation: u64,
        argv: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut command = Command::new(flea::bytename::text_name(&argv[0]));
        command
            .args(flea::bytename::args(&argv[1..]))
            .stdin(if proc == Proc::Receive {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (lines, heard) = async_channel::bounded::<Result<String, i32>>(16);
        let run = self.menu.providers.airdrop_pids.claim(proc, generation);
        let catalog = self.locale.catalog.clone();
        std::thread::spawn(move || {
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(error) => {
                    let why = flea::json::escape(&format!("{}: {error}", argv[0]));
                    let _ = lines
                        .send_blocking(Ok(format!(r#"{{"event":"failed","reason":"{why}"}}"#)));
                    super::airdrop_pids::reaped(&run);
                    let _ = lines.send_blocking(Err(-1));
                    return;
                }
            };
            super::airdrop_pids::started(&run, child.id());
            if let Some(stdout) = child.stdout.take() {
                if let Some(stdin) = child.stdin.take() {
                    airdrop_ask::serve(
                        stdout,
                        stdin,
                        |ask| airdrop_ask::ask(&catalog, ask),
                        |line| {
                            if cli::event(&line, "progress").is_none() {
                                let _ = lines.send_blocking(Ok(line));
                            }
                        },
                    );
                } else {
                    cli::lines(stdout, cli::EVENT_LIMIT, |line| {
                        let _ = lines.send_blocking(Ok(line.to_string()));
                    });
                }
            }
            let code = child.wait().ok().and_then(|status| status.code());
            super::airdrop_pids::reaped(&run);
            let _ = lines.send_blocking(Err(code.unwrap_or(-1)));
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(message) = heard.recv().await {
                let done = message.is_err();
                let _ = this.update_in(cx, |shell, window, cx| {
                    let catalog = shell.locale.catalog.clone();
                    let air = &mut shell.menu.providers.airdrop;
                    let acts = match &message {
                        Ok(line) => air.line(proc, generation, line, now_ms(), &catalog),
                        Err(code) => {
                            let acts = air.ended(proc, generation, *code, now_ms(), &catalog);
                            shell.menu.providers.airdrop_pids.ended(proc, generation);
                            acts
                        }
                    };
                    shell.airdrop_acts(side, acts, window, cx);
                });
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    // The machine's radio is read off the window's thread after its earlier asks, and with `claim` a look that finds no radio up takes the machine's lock; None when a Receiving choice came meanwhile.
    pub(super) fn airdrop_probe(
        &mut self,
        claim: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Option<&Seen>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let air = &mut self.menu.providers.airdrop;
        let (done, next) = async_channel::bounded::<()>(1);
        let (probe, asks, before) = (air.shared.probe(), air.asks, air.shared.io.replace(next));
        let (looked, seen) = async_channel::bounded(1);
        // The whole chain runs on the background executor, so a quit that ends the event loop never holds it up.
        cx.background_executor()
            .spawn(async move {
                if let Some(before) = before {
                    let _ = before.recv().await;
                }
                let seen = probe.seen();
                let lock = (claim && !seen.has_owner())
                    .then(|| probe.claim())
                    .flatten();
                let _ = looked.try_send((seen, lock));
                drop(done);
            })
            .detach();
        cx.spawn_in(window, async move |this, cx| {
            let Ok((seen, lock)) = seen.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |shell, window, cx| {
                let air = &mut shell.menu.providers.airdrop;
                air.shared.offer(lock);
                let fresh = air.asks == asks;
                then(shell, fresh.then_some(&seen), window, cx);
                // A lock no step took goes back here, after the window's earlier writes.
                shell.airdrop_write(cx);
            });
        })
        .detach();
    }

    // The machine's state this window changed is written off its thread, after its earlier looks, asks and writes.
    pub(super) fn airdrop_write(&mut self, cx: &mut Context<Self>) {
        let shared = &mut self.menu.providers.airdrop.shared;
        let Some((dir, writes)) = shared.writes() else {
            return;
        };
        let (done, next) = async_channel::bounded::<()>(1);
        let before = shared.io.replace(next);
        cx.background_executor()
            .spawn(async move {
                if let Some(before) = before {
                    let _ = before.recv().await;
                }
                writes.into_iter().for_each(|write| write.run(&dir));
                drop(done);
            })
            .detach();
    }

    // A look that a Receiving choice overtook is taken again, so what it shows is never older than that choice.
    pub(super) fn airdrop_look(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &Seen, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.airdrop_probe(
            false,
            window,
            cx,
            move |shell, seen, window, cx| match seen {
                Some(seen) => then(shell, seen, window, cx),
                None => shell.airdrop_look(window, cx, then),
            },
        );
    }

    pub(super) fn airdrop_ask_stop(&mut self, cx: &mut Context<Self>) {
        let air = &mut self.menu.providers.airdrop;
        let (done, next) = async_channel::bounded::<()>(1);
        let (probe, before, unwritten) = (
            air.shared.probe(),
            air.shared.io.replace(next),
            air.shared.hold(),
        );
        // Detached, so a stop asked just before the window closes is still written.
        cx.background_executor()
            .spawn(async move {
                if let Some(before) = before {
                    let _ = before.recv().await;
                }
                probe.ask_stop();
                drop(unwritten);
                drop(done);
            })
            .detach();
    }

    // While the radio is up, the owner answers another window's Off and a reader follows the owner's radio.
    pub(super) fn airdrop_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.menu.providers.airdrop.watch() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(WATCH).await;
            let (done, going) = async_channel::bounded(1);
            let asked = this.update_in(cx, |shell, window, cx| {
                // A Receiving On waiting for the radio to come free has this look take the lock.
                let air = &shell.menu.providers.airdrop;
                let claim = air.waits() && air.claims();
                if air.external_receiver() && !air.queries.reading {
                    shell.airdrop_status(false, window, cx);
                }
                shell.airdrop_probe(claim, window, cx, move |shell, seen, window, cx| {
                    // A look a Receiving choice overtook waits for the next second.
                    let Some(seen) = seen else {
                        let _ = done.try_send(true);
                        return;
                    };
                    let catalog = shell.locale.catalog.clone();
                    let (acts, going) = shell.menu.providers.airdrop.tick(now_ms(), &catalog, seen);
                    let side = shell.focus_side;
                    shell.airdrop_acts(side, acts, window, cx);
                    let _ = done.try_send(going);
                });
            });
            if asked.is_err() || !matches!(going.recv().await, Ok(true)) {
                break;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(body: &str) -> Vec<String> {
        ["sh", "-c", body].map(String::from).to_vec()
    }

    #[test]
    fn l8_a_query_keeps_its_last_record_and_a_hung_or_flooding_one_is_given_up() {
        let limit = Duration::from_secs(20);
        let (code, answer) = capture_within(&script("echo a; echo b; exit 3"), limit).unwrap();
        assert_eq!((code, answer.as_str()), (3, "b"));
        let hung = capture_within(&script("sleep 600"), Duration::from_millis(200)).unwrap_err();
        assert_eq!(hung.kind(), std::io::ErrorKind::TimedOut);
        let flood = capture_within(&script("yes"), limit).unwrap_err();
        assert_eq!(flood.kind(), std::io::ErrorKind::InvalidData);
    }
}
