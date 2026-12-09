use super::{
    evaluated, fake_hyprctl, lua_exit_rule, lua_owned_rule, Inputs, Sources, Tagger, GLASSY,
    GLASSY_46, OPAQUE,
};
use crate::compositor::tests::Fixture;

fn start_glassy(toggle: &str, alpha: &str, inputs: Inputs) -> (Fixture, Tagger) {
    let root = Fixture::new();
    let (home, state) = (root.0.join("home"), root.0.join("state"));
    let toggles = state.join("omarchy/toggles/hypr");
    std::fs::create_dir_all(&toggles).unwrap();
    std::fs::write(toggles.join("window-glassy.lua"), toggle).unwrap();
    std::fs::create_dir_all(home.join(".config/omarchy")).unwrap();
    std::fs::write(home.join(".config/omarchy/shell.toml"), alpha).unwrap();
    std::fs::write(root.0.join("props"), "0.75 0.75\n").unwrap();
    let tagger = Tagger::new(
        std::process::id(),
        fake_hyprctl(&root.0),
        Sources::under(&home, &state),
    );
    tagger.lock().followed = Some(inputs);
    tagger.pass();
    (root, tagger)
}

fn recorded(root: &Fixture) -> String {
    std::fs::read_to_string(root.0.join("evals")).unwrap()
}

#[test]
fn glassy_rule_wildcard_preserves_automatic_translucent_grounds() {
    let inputs = Inputs::resolve("", "", "", false, true);
    assert!(inputs.wanted_alpha < 255 && inputs.chrome_inks.is_some());
    let (root, _) = start_glassy(GLASSY_46, "", inputs);
    assert_eq!(recorded(&root).trim_end(), evaluated(Some((1., 1.))));
}

#[test]
fn glassy_rule_preserves_the_opaque_contrast_floor() {
    let colors = "background = \"#808080\"\nforeground = \"#ffffff\"\n";
    let inputs = Inputs::resolve(colors, "", "", false, true);
    assert!(inputs.wanted_alpha == 255 && inputs.chrome_inks.is_some());
    for toggle in [GLASSY, GLASSY_46] {
        let (root, _) = start_glassy(toggle, "", inputs);
        assert_eq!(recorded(&root).trim_end(), evaluated(Some((1., 1.))));
    }
}

#[test]
fn glassy_rule_wildcard_preserves_explicit_background_alpha() {
    for (alpha, expected) in [("0.0", 0), ("0.5", 128), ("1.0", 255)] {
        let shell = format!("[flea]\nbackground-alpha = {alpha}\n");
        let inputs = Inputs::resolve("", "", &shell, false, true);
        assert_eq!(inputs.wanted_alpha, expected);
        let (root, _) = start_glassy(GLASSY_46, &shell, inputs);
        assert_eq!(
            recorded(&root).trim_end(),
            evaluated(Some((1., 1.))),
            "{alpha}"
        );
    }
}

#[test]
fn glassy_rule_opaque_wildcard_needs_no_override_for_explicit_alpha() {
    let shell = "[flea]\nbackground-alpha = 0.5\n";
    let inputs = Inputs::resolve("", "", shell, false, true);
    let (root, tagger) = start_glassy(r#"o.window(".*", { opacity = "1 1" })"#, shell, inputs);
    assert_eq!(recorded(&root).trim_end(), evaluated(None));
    assert_eq!(tagger.lock().ruled, Some(false));
}

#[test]
fn glassy_rule_warns_about_malformed_wildcard_with_explicit_alpha() {
    // The process-wide warning starts fresh in the child, independent of parallel tests.
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    const CHILD: &str = "FLEA_GLASSY_PARSE_WARNING_CHILD";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        let shell = "[flea]\nbackground-alpha = 0.5\n";
        let inputs = Inputs::resolve("", "", shell, false, true);
        let (root, _) = start_glassy(r#"o.window(".*", { opacity = "broken" })"#, shell, inputs);
        assert_eq!(recorded(&root).trim_end(), evaluated(None));
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .output()
        .unwrap();
    assert!(child.status.success(), "{child:?}");
    assert!(String::from_utf8_lossy(&child.stdout).contains("test result: ok. 1 passed;"));
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        stderr.contains("Omarchy's Glassy toggle has no opacity rule Flea can follow"),
        "{stderr}"
    );
}

#[test]
fn glassy_rule_wildcard_rearms_after_reload_and_cleans_up_on_mode_switch() {
    for opaque in [false, true] {
        let inputs = Inputs::resolve("", "", "", false, true);
        let (root, tagger) = start_glassy(GLASSY_46, "", inputs);
        let toggles = root.0.join("state/omarchy/toggles/hypr");
        std::fs::write(root.0.join("props"), "0.75 0.75\n").unwrap();
        tagger.pass();
        std::fs::remove_file(toggles.join("window-glassy.lua")).unwrap();
        if opaque {
            std::fs::write(toggles.join("window-opaque.lua"), OPAQUE).unwrap();
        }
        tagger.pass();
        assert_eq!(tagger.lock().ruled, Some(false));
        assert_eq!(tagger.lock().tagged.contains("0x1a"), !opaque);
        let enabled = evaluated(Some((1., 1.)));
        assert_eq!(
            recorded(&root),
            format!("{enabled}\n{enabled}\n{}\n", evaluated(None))
        );
    }
}

#[test]
fn glassy_rule_runtime_switch_to_transparent_disables_the_rule() {
    let root = crate::compositor::tests::Fixture::new();
    let (home, state) = (root.0.join("home"), root.0.join("state"));
    let toggles = state.join("omarchy/toggles/hypr");
    std::fs::create_dir_all(&toggles).unwrap();
    let glassy = toggles.join("window-glassy.lua");
    std::fs::write(&glassy, GLASSY).unwrap();
    std::fs::write(root.0.join("props"), "1 1\n").unwrap();
    let tagger = Tagger::new(
        std::process::id(),
        fake_hyprctl(&root.0),
        Sources::under(&home, &state),
    );
    tagger.pass();
    assert_eq!(tagger.lock().ruled, Some(true));
    assert_eq!(
        std::fs::read_to_string(root.0.join("rule")).unwrap(),
        "enabled\n"
    );
    std::fs::remove_file(&glassy).unwrap();
    tagger.pass();
    assert_eq!(tagger.lock().ruled, Some(false));
    assert_eq!(
        std::fs::read_to_string(root.0.join("rule")).unwrap(),
        "disabled\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("evals")).unwrap(),
        format!("{}\n{}\n", evaluated(Some((0.75, 0.75))), evaluated(None))
    );
}

#[test]
fn glassy_rule_clean_exit_disables_only_its_own_enabled_rule() {
    let root = crate::compositor::tests::Fixture::new();
    let (home, state) = (root.0.join("home"), root.0.join("state"));
    let toggles = state.join("omarchy/toggles/hypr");
    std::fs::create_dir_all(&toggles).unwrap();
    std::fs::write(toggles.join("window-glassy.lua"), GLASSY).unwrap();
    std::fs::write(root.0.join("props"), "1 1\n").unwrap();
    let tagger = Tagger::new(
        std::process::id(),
        fake_hyprctl(&root.0),
        Sources::under(&home, &state),
    );
    tagger.pass();
    assert_eq!(tagger.lock().ruled, Some(true));
    tagger.stop();
    assert_eq!(tagger.lock().ruled, Some(false));
    assert_eq!(
        std::fs::read_to_string(root.0.join("rule")).unwrap(),
        "disabled\n"
    );
    // Neither a queued rerun nor a second stop may reinstall or disable the rule again.
    tagger.pass();
    tagger.retag();
    tagger.stop();
    assert!(!tagger.lock().busy);
    assert_eq!(
        std::fs::read_to_string(root.0.join("evals")).unwrap(),
        format!(
            "{}\n{}\n",
            evaluated(Some((0.75, 0.75))),
            lua_exit_rule(std::process::id()).replace('\n', " ")
        )
    );
    let fresh = Tagger::new(
        std::process::id(),
        fake_hyprctl(&root.0),
        Sources::under(&home, &state),
    );
    fresh.stop();
    assert_eq!(
        recorded(&root).lines().count(),
        2,
        "a tagger that never used the rule leaves it alone on exit"
    );
}

#[test]
fn glassy_rule_emits_lua_for_the_atomic_ownership_recheck() {
    for (name, script) in [
        ("enable11", lua_owned_rule(11, Some((0.75, 0.75)))),
        ("enable22", lua_owned_rule(22, Some((0.75, 0.75)))),
        ("exit11", lua_exit_rule(11)),
        ("exit22", lua_exit_rule(22)),
        ("disable", lua_owned_rule(11, None)),
    ] {
        assert!(script.contains("hl.window_rule("));
        println!("GLASSY_LUA_BEGIN {name}\n{script}\nGLASSY_LUA_END {name}");
    }
}

#[test]
fn glassy_rule_exit_preserves_a_survivor_then_last_process_cleans_up() {
    exit_pair(false);
}

#[test]
fn glassy_rule_overlapping_exits_clear_even_if_both_clients_remain_listed() {
    exit_pair(true);
}

#[test]
fn glassy_rule_fake_clients_change_without_rewriting_the_executable() {
    let root = crate::compositor::tests::Fixture::new();
    let hyprctl = fake_hyprctl(&root.0);
    let script = std::fs::read(&hyprctl).unwrap();
    let mut permissions = std::fs::metadata(&hyprctl).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&hyprctl, permissions).unwrap();
    let next_pid = std::process::id() + 1;
    std::fs::write(
        root.0.join("clients"),
        format!("[{{\"address\":\"0x2b\",\"pid\":{next_pid},\"class\":\"com.thisisgm.flea\"}}]"),
    )
    .unwrap();
    let output = std::process::Command::new(&hyprctl)
        .args(["clients", "-j"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        crate::window::glass_tag::own_addresses(
            &String::from_utf8(output.stdout).unwrap(),
            next_pid,
        ),
        ["0x2b"]
    );
    assert_eq!(std::fs::read(&hyprctl).unwrap(), script);
}

fn exit_pair(retain_closed: bool) {
    let root = crate::compositor::tests::Fixture::new();
    let (home, state) = (root.0.join("home"), root.0.join("state"));
    let toggles = state.join("omarchy/toggles/hypr");
    std::fs::create_dir_all(&toggles).unwrap();
    std::fs::write(toggles.join("window-glassy.lua"), GLASSY_46).unwrap();
    std::fs::write(root.0.join("base-props"), "0.75 0.75\n").unwrap();
    std::fs::write(root.0.join("props"), "0.75 0.75\n").unwrap();
    let hyprctl = fake_hyprctl(&root.0);
    let first = Tagger::new(
        std::process::id(),
        hyprctl.clone(),
        Sources::under(&home, &state),
    );
    let inputs = Inputs::resolve("", "", "", false, true);
    first.lock().followed = Some(inputs);
    first.pass();
    assert_eq!(first.lock().ruled, Some(true));
    let next_pid = std::process::id() + 1;
    let clients =
        format!("[{{\"address\":\"0x2b\",\"pid\":{next_pid},\"class\":\"com.thisisgm.flea\"}}]");
    std::fs::write(root.0.join("clients"), clients).unwrap();
    let survivor = Tagger::new(next_pid, hyprctl, Sources::under(&home, &state));
    survivor.lock().followed = Some(inputs);
    survivor.pass();
    assert_eq!(survivor.lock().ruled, Some(true));
    if retain_closed {
        std::fs::write(root.0.join("clients"), format!(
            "[{{\"address\":\"0x1a\",\"pid\":{},\"class\":\"com.thisisgm.flea\"}},{{\"address\":\"0x2b\",\"pid\":{next_pid},\"class\":\"com.thisisgm.flea\"}}]",
            std::process::id()
        )).unwrap();
    }
    first.stop();
    assert_eq!(
        std::fs::read_to_string(root.0.join("props")).unwrap(),
        "1 1\n",
        "closing the enabling process must preserve a surviving Flea window's look"
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("evals"))
            .unwrap()
            .lines()
            .count(),
        3
    );
    if !retain_closed {
        std::fs::write(root.0.join("clients"), "[]").unwrap();
    }
    survivor.stop();
    assert_eq!(
        std::fs::read_to_string(root.0.join("rule")).unwrap(),
        "disabled\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("evals"))
            .unwrap()
            .lines()
            .count(),
        4
    );
}
