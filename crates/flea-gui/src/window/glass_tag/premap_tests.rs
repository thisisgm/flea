//! The Glassy rule is in place before a window maps, and the window that opens is tagged without the rerun gap.
use super::*;
use crate::window::glass_tag::Mode;
use std::path::Path;

// A fake hyprctl that logs each command name and lists the clients the test wrote; nothing of this process has mapped.
fn fixture(root: &Path, glassy: bool) -> Tagger {
    if glassy {
        let toggles = root.join("omarchy/toggles/hypr");
        std::fs::create_dir_all(&toggles).unwrap();
        let rule = "o.window(\"org\\\\.gnome\\\\.Nautilus\", { opacity = \"0.75 0.75\" })\n";
        std::fs::write(toggles.join("window-glassy.lua"), rule).unwrap();
    }
    std::fs::write(root.join("clients"), "[]").unwrap();
    let body = format!(
        "#!/bin/sh\nd='{}'\necho \"$1\" >> \"$d/log\"\ncase \"$1\" in\nclients) cat \"$d/clients\" ;;\ngetprop) echo 1 ;;\n*) echo ok ;;\nesac\n",
        root.display()
    );
    let script = root.join("hyprctl");
    flea::executable_file::write(&script, body.as_bytes(), 0o700).unwrap();
    Tagger::new(
        std::process::id(),
        script.into_os_string(),
        Sources::under(root, root),
    )
}

fn log(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("log")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn the_glassy_rule_is_armed_before_any_window_maps() {
    let dir = crate::dirwake::tests::scratch("glass-premap");
    let tagger = fixture(dir.path(), true);
    tagger.pass();
    assert_eq!(tagger.lock().ruled, Some(true));
    assert_eq!(log(dir.path()), ["eval", "clients"], "the rule goes first");
    tagger.pass();
    assert_eq!(
        log(dir.path()),
        ["eval", "clients", "clients"],
        "a second pass before the map keeps the rule it set"
    );
}

#[test]
fn an_owner_that_has_not_mapped_keeps_its_claim_for_a_while() {
    let enable = lua_owned_rule(41, Some((0.9, 0.8)));
    assert!(
        enable.contains("owners[41] = live[41] or now and now + 30 or true"),
        "{enable}"
    );
    // Another Flea closing prunes only claims that are neither mapped nor still inside their time.
    let exit = lua_exit_rule(42);
    assert!(
        exit.contains("if live[owner] then owners[owner] = true"),
        "{exit}"
    );
    assert!(
        exit.contains("type(held) ~= \"number\" or not now or held < now"),
        "{exit}"
    );
}

#[test]
fn a_window_opening_mid_pass_is_tagged_as_that_pass_ends() {
    let dir = crate::dirwake::tests::scratch("glass-urgent");
    let tagger = fixture(dir.path(), false);
    let (ended, passes) = std::sync::mpsc::channel();
    tagger.lock().ended = Some(ended);
    let held = tagger.pass_gate.lock().unwrap();
    tagger.retag();
    std::fs::write(
        dir.path().join("clients"),
        format!(r#"[{{"address":"0x1a","pid":{}}}]"#, std::process::id()),
    )
    .unwrap();
    tagger.retag_now();
    assert_eq!(
        tagger.lock().rerun,
        Rerun::Now,
        "an opening window never waits out the gap"
    );
    drop(held);
    for _ in 0..2 {
        passes.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    assert!(tagger.lock().tagged.contains("0x1a"));
    let clients = log(dir.path())
        .iter()
        .filter(|name| *name == "clients")
        .count();
    assert_eq!(clients, 2, "one pass, then exactly one more");
}

fn opening_with_held_reply(cx: &mut gpui::TestAppContext, expires: bool) {
    use crate::window::glass::Inputs;
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::rc::Rc;

    cx.executor().allow_parking();
    let dir = crate::dirwake::tests::scratch("glass-wait");
    let socket = dir.path().join("control");
    let listener = UnixListener::bind(&socket).unwrap();
    let tagger = fixture(dir.path(), true).with_control(socket);
    // Over 64 KiB, which the launch reader takes for no Glassy at all; the tagger still asks for the rule.
    let toggle = dir.path().join("omarchy/toggles/hypr/window-glassy.lua");
    let rule = std::fs::read_to_string(&toggle).unwrap();
    std::fs::write(&toggle, rule + &" ".repeat(64 * 1024)).unwrap();
    let (questions, incoming) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = String::new();
            stream.read_to_string(&mut command).unwrap();
            questions.send((command, stream)).unwrap();
        }
    });
    let inputs = Inputs::default();
    assert_ne!(inputs.mode, Mode::Glassy);
    let premap = tagger.first_pass(inputs);
    let (enable, mut reply) = incoming.recv_timeout(Duration::from_secs(1)).unwrap();
    assert!(enable.starts_with("/eval -- flea-glassy enable "));
    let opened = Rc::new(Cell::new(false));
    let _opening = cx.update(|cx| {
        let opened = opened.clone();
        premap.before_open(cx, move |_| {
            opened.set(true);
            gpui::Task::ready(())
        })
    });
    cx.run_until_parked();
    assert!(
        !opened.get(),
        "the window request must wait for the enable reply"
    );

    if expires {
        cx.executor().advance_clock(Duration::from_millis(349));
        cx.run_until_parked();
        assert!(!opened.get());
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.run_until_parked();
        assert!(
            opened.get(),
            "a silent compositor must not hold the window past the limit"
        );
    }

    reply.write_all(b"ok").unwrap();
    drop(reply);
    let (query, mut clients) = incoming.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(query, "j/clients");
    cx.run_until_parked();
    let opened_before_clients = opened.get();
    clients.write_all(b"[]").unwrap();
    server.join().unwrap();
    assert!(
        opened_before_clients,
        "the window request must not wait for the client list"
    );
}

#[gpui::test]
fn the_window_request_waits_for_the_enable_reply_only(cx: &mut gpui::TestAppContext) {
    opening_with_held_reply(cx, false);
}

#[gpui::test]
fn the_window_request_proceeds_when_the_enable_reply_times_out(cx: &mut gpui::TestAppContext) {
    opening_with_held_reply(cx, true);
}

// A pipe is a file that answers when somebody writes to it, so the test decides how late the Glassy file is read.
fn opening_with_a_late_file(cx: &mut gpui::TestAppContext, answers: bool) {
    use std::cell::Cell;
    use std::rc::Rc;

    cx.executor().allow_parking();
    let dir = crate::dirwake::tests::scratch("glass-late");
    let tagger = fixture(dir.path(), true);
    let toggle = dir.path().join("omarchy/toggles/hypr/window-glassy.lua");
    let rule = std::fs::read_to_string(&toggle).unwrap();
    std::fs::remove_file(&toggle).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&toggle).status();
    assert!(made.unwrap().success());
    let (ended, passes) = std::sync::mpsc::channel();
    tagger.lock().ended = Some(ended);
    let premap = tagger.first_pass(Default::default());
    let opened = Rc::new(Cell::new(false));
    let _opening = cx.update(|cx| {
        let opened = opened.clone();
        premap.before_open(cx, move |_| {
            opened.set(true);
            gpui::Task::ready(())
        })
    });
    cx.executor().advance_clock(Duration::from_millis(349));
    cx.run_until_parked();
    assert!(!opened.get(), "the window opened before the file was read");
    if !answers {
        cx.executor().advance_clock(Duration::from_millis(1));
        cx.run_until_parked();
        assert!(opened.get(), "a file that does not answer held the window");
    }
    std::fs::write(&toggle, rule).unwrap();
    passes.recv_timeout(Duration::from_secs(5)).unwrap();
    cx.run_until_parked();
    assert!(opened.get());
    assert_eq!(log(dir.path()), ["eval", "clients"]);
}

#[gpui::test]
fn the_window_request_waits_for_a_late_glassy_file(cx: &mut gpui::TestAppContext) {
    opening_with_a_late_file(cx, true);
}

#[gpui::test]
fn a_glassy_file_that_never_answers_holds_the_window_to_the_same_limit(
    cx: &mut gpui::TestAppContext,
) {
    opening_with_a_late_file(cx, false);
}
