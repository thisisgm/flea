//! The strip's own lines against a real backend process, which answers a query only while its session stands.
use super::*;
use crate::presentation::fixture::Fixture;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

struct Real {
    child: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl Real {
    fn start() -> Self {
        let backend = std::env::var("FLEA_G12_BACKEND").expect("FLEA_G12_BACKEND names a backend");
        let mut child = Command::new(backend)
            .arg("--backend")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let input = child.stdin.take().unwrap();
        Self {
            child,
            input,
            lines,
        }
    }

    /// Hands over every line the pane sends and every answer to it, until both are quiet; returns what the pane sent.
    fn serve(&mut self, shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
        let mut all = Vec::new();
        loop {
            let asked = sent();
            for line in &asked {
                writeln!(self.input, "{line}").unwrap();
            }
            let mut answers = Vec::new();
            while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(300)) {
                answers.push(line);
            }
            if asked.is_empty() && answers.is_empty() {
                return all;
            }
            all.extend(asked);
            wire(shell, cx, &answers);
        }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[gpui::test]
#[ignore = "requires FLEA_G12_BACKEND naming the matching backend"]
fn outline_kinds_turned_in_an_empty_strip_still_find_a_name(cx: &mut TestAppContext) {
    let fixture = Fixture::new("outline-strip");
    fixture.mkdir(&fixture.path().join("A"));
    fixture.write(&fixture.path().join("A/inside.txt"), "x");
    let folder = fixture.path().to_str().unwrap().to_owned();
    let mut real = Real::start();
    let (shell, cx) = open_root_with(cx, SETTLED, None);
    land(&shell, cx, "/files", opened(), 1);
    sent();
    // The window's own first listing came from the fixture, so the process starts level with it.
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.greatest_listing = 0;
    });
    go(&shell, cx, &folder);
    real.serve(&shell, cx);
    stands(&shell, cx, &["A"], &[]);
    click_mark(&shell, cx, 0);
    real.serve(&shell, cx);
    stands(&shell, cx, &["A", "A/inside.txt"], &["A"]);
    key(cx, "ctrl-3");
    real.serve(&shell, cx);
    stands(&shell, cx, &["A"], &[]);

    // Left before a query, the strip changes nothing.
    key(cx, "ctrl-g");
    key(cx, "escape");
    let lines = real.serve(&shell, cx);
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");
    stands(&shell, cx, &["A"], &[]);

    for chord in ["f", "ctrl-g", "ctrl-g", "i", "n", "s"] {
        key(cx, chord);
    }
    real.serve(&shell, cx);
    stands(&shell, cx, &["A/inside.txt"], &[]);
    let answered = shell.read_with(cx, |shell, _| {
        let session = &shell.panes[0].as_ref().unwrap().search.owner.session;
        (session.answered == session.r#gen, session.total)
    });
    assert_eq!(answered, (true, 1), "the typed generation is answered");

    key(cx, "escape");
    real.serve(&shell, cx);
    assert_eq!(view(&shell, cx), View::Grid);
    stands(&shell, cx, &["A"], &[]);
    key(cx, "ctrl-1");
    real.serve(&shell, cx);
    stands(&shell, cx, &["A", "A/inside.txt"], &["A"]);
    fixture.cleanup();
}

// Every line reaches the process in the pane's order, so the names come back after the strip is up.
#[gpui::test]
#[ignore = "requires FLEA_G12_BACKEND naming the matching backend"]
fn outline_kinds_of_wait_for_a_name_never_end_a_search(cx: &mut TestAppContext) {
    let fixture = Fixture::new("outline-names");
    fixture.mkdir(&fixture.path().join("A"));
    fixture.write(&fixture.path().join("A/inside.txt"), "x");
    for at in 0..900 {
        fixture.write(&fixture.path().join(format!("z{at:03}.txt")), "");
    }
    let folder = fixture.path().to_str().unwrap().to_owned();
    let mut real = Real::start();
    let (shell, cx) = open_root_with(cx, SETTLED, None);
    land(&shell, cx, "/files", opened(), 1);
    sent();
    shell.update(cx, |shell, _| {
        shell.panes[0].as_mut().unwrap().pane.greatest_listing = 0;
    });
    go(&shell, cx, &folder);
    real.serve(&shell, cx);
    click_mark(&shell, cx, 0);
    real.serve(&shell, cx);
    set_in_place(&shell, cx, false);
    real.serve(&shell, cx);
    assert_eq!(open_rows(&shell, cx, 0), ["A"]);
    for closes in [false, true] {
        shell.update(cx, |shell, _| {
            *shell.panes[0].as_mut().unwrap().selected = vec![800];
        });
        if closes {
            click_mark(&shell, cx, 0);
        } else {
            key(cx, "ctrl-3");
            key(cx, "ctrl-1");
        }
        for chord in ["f", "i", "n", "s"] {
            key(cx, chord);
        }
        let lines = real.serve(&shell, cx);
        assert!(lines.iter().any(|line| command(line) == "paths"));
        stands(&shell, cx, &["A/inside.txt"], &[]);
        key(cx, "escape");
        real.serve(&shell, cx);
        let open: &[&str] = if closes { &[] } else { &["A"] };
        assert_eq!(open_rows(&shell, cx, 0), open);
        let gate = shell.read_with(cx, |shell, _| shell.panes[0].as_ref().unwrap().nav.gate);
        assert!(!gate.paths_pending && gate.paths_orphans == 0, "{gate:?}");
    }
    fixture.cleanup();
}
