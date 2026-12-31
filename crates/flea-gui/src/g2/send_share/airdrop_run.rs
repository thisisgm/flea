//! The window's AirDrop CLI runs as host processes: doctor, radio, receiver and browse, and the look a second while the radio is up.
use super::airdrop::Proc;
use super::airdrop_shared::Seen;
use super::join::now_ms;
use crate::state::Shell;
use flea::ui_logic_send_share::{airdrop as cli, airdrop_ask};
use gpui::{Context, Window};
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
    let child = Command::new(flea::bytename::text_name(&argv[0]))
        .args(flea::bytename::args(&argv[1..]))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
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
        self.menu.providers.airdrop.shared.executor = Some(cx.background_executor().clone());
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
            let code = super::airdrop_pids::wait_and_reap(&run, &mut child);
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
        air.shared.executor = Some(cx.background_executor().clone());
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
        shared.executor = Some(cx.background_executor().clone());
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
        air.shared.executor = Some(cx.background_executor().clone());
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

    #[gpui::test]
    fn l8_pid_fallback_reaps_under_run_lock_without_reuse_window(cx: &mut gpui::TestAppContext) {
        use std::path::PathBuf;
        use std::time::Instant;

        let output = Command::new("mktemp")
            .args(["-d", "/tmp/flea-l8-pidfall.XXXXXXXX"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
        let pid_file = root.join("pid");
        let hold1 = root.join("hold1");
        let hold2 = root.join("hold2");
        std::fs::write(&hold1, "").unwrap();
        std::fs::write(&hold2, "").unwrap();
        let cmd = format!(
            "echo $$ > \"{}\"; while [ -f \"{}\" ]; do sleep 0.01; done; exec 1>&-; while [ -f \"{}\" ]; do sleep 0.01; done",
            pid_file.display(),
            hold1.display(),
            hold2.display()
        );

        let (backend, _lines) = crate::backend::Backend::test_lines();
        let (shell, mut cx) =
            cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
        let run = shell.update_in(&mut cx, |shell, window, cx| {
            shell.airdrop_start(0, Proc::Browse, 1, script(&cmd), window, cx);
            super::super::airdrop_pids::tests::held_run(
                &shell.menu.providers.airdrop_pids,
                Proc::Browse,
            )
            .expect("claimed run")
        });

        let started = Instant::now();
        let pid: u32 = loop {
            if super::super::airdrop_pids::tests::is_started(&run)
                && let Ok(text) = std::fs::read_to_string(&pid_file)
                && let Ok(parsed) = text.trim().parse::<u32>()
            {
                break parsed;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "worker never recorded pid or pidfd"
            );
            std::thread::sleep(Duration::from_millis(10));
        };

        // Switch the run into non-pidfd PID fallback mode before stdout closes.
        super::super::airdrop_pids::tests::force_pid_fallback(&run, pid);
        let _ = std::fs::remove_file(&hold1);
        std::thread::sleep(Duration::from_millis(60));

        // Hold the run lock while the child exits: reaping must wait for the lock so PID cannot be reused while run.pid is set.
        let proc_stat = format!("/proc/{pid}/stat");
        let guard = run.lock().unwrap();
        let _ = std::fs::remove_file(&hold2);
        std::thread::sleep(Duration::from_millis(150));
        let still_unreaped_while_locked = std::path::Path::new(&proc_stat).exists();
        drop(guard);

        let settle = Instant::now();
        while !super::super::airdrop_pids::tests::is_exited(&run)
            && settle.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            still_unreaped_while_locked,
            "PID fallback child was reaped without holding the run lock, exposing a PID-reuse signal race"
        );
        assert!(super::super::airdrop_pids::tests::is_exited(&run));
    }
}
