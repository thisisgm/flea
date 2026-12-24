//! The Glassy rule is in place before a window maps, and the window that opens is tagged without the rerun gap.
use super::*;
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
