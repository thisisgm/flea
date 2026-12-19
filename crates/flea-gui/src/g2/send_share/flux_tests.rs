use super::*;
use crate::backend::Backend;
use crate::g2::context_menus::{
    lines::Env,
    menu::{Face, Menu, Outcome},
};
use crate::g2::device_rail::bfx_net_tests::Root;
use crate::g2::send_share::seams::{ProviderState, Wire};
use crate::list::Typeface;
use crate::state::tests::shell_with;
use flea::ui_logic_context_menus::{
    build::{listing_entries, Context},
    fit::Rect,
    Entry,
};
use flea::ui_logic_send_share::providers::Facts;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const READY: &str = r#"{"devices":[
    {"id":"phone","name":"Pixel","paired":true,"online":true},
    {"id":"a","name":"mac","paired":true,"online":true},
    {"id":"c","name":"mac","paired":true,"online":true},
    {"id":" raw ","name":"","paired":true,"online":false}
]}"#;

struct Pipe;
impl Wire for Pipe {
    fn send(&self, _: String) -> bool {
        false
    }
}

fn states(on: bool, failed: bool) -> [ProviderState; 1] {
    [ProviderState {
        plugin: Role::Flux.plugin_id().into(),
        enabled: on,
        failed,
    }]
}

fn facts(program: &str) -> Facts {
    Facts {
        installed: vec![Role::Flux],
        flux_command: program.into(),
        ..Facts::default()
    }
}

fn generation(actions: &[Action]) -> u64 {
    actions
        .iter()
        .find_map(|action| match action {
            Action::Run(RunKind::FluxStatus(generation), _) => Some(*generation),
            _ => None,
        })
        .expect("Flux status action")
}

#[test]
fn closes_cancels_and_discards_late_or_superseded_status_replies() {
    let mut sender = ProviderSend::default();
    let facts = facts("/fixture/flux-cli");
    let on = states(true, false);
    let requested = generation(&sender.menu_opened(&Pipe, &facts, Some(&on), &[], 0));
    sender.menu_closed();
    let builds = sender.builds.get();
    assert!(!sender.flux.checking());
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert!(sender.flux.status.peers.is_empty());
    assert_eq!(sender.builds.get(), builds);

    let requested = generation(&sender.menu_opened(&Pipe, &facts, Some(&on), &[], 0));
    assert!(sender
        .menu_opened(&Pipe, &facts, Some(&on), &[], 0)
        .is_empty());
    let next = generation(
        &sender
            .flux_done(requested, status(READY, 0, ""))
            .expect("restart"),
    );
    assert_ne!(requested, next);
    assert!(sender.flux.status.peers.is_empty());
    assert!(sender.flux.checking());
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert_eq!(
        sender.flux_done(next, status("", 124, "")),
        Some(Vec::new())
    );
    assert_eq!(sender.flux.status.code, "timeout");
}

#[test]
fn hides_flux_unless_executable_and_plugin_are_available() {
    let mut sender = ProviderSend::default();
    let on = states(true, false);
    for (facts, states, hidden) in [
        (facts(""), on.clone(), vec![]),
        (facts("/fixture/flux-cli"), states(false, false), vec![]),
        (facts("/fixture/flux-cli"), states(true, true), vec![]),
        (facts("/fixture/flux-cli"), on.clone(), vec!["flux".into()]),
    ] {
        assert!(sender
            .menu_opened(&Pipe, &facts, Some(&states), &hidden, 0)
            .is_empty());
        assert!(!sender.row_on(Role::Flux));
    }
    let requested =
        generation(&sender.menu_opened(&Pipe, &facts("/fixture/flux-cli"), Some(&on), &[], 0));
    sender.states_changed(Some(&states(false, false)), &[]);
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert!(sender.flux.status.peers.is_empty());
}

#[gpui::test]
fn real_flux_worker_decodes_large_status_sends_files_and_reports_exit(
    cx: &mut gpui::TestAppContext,
) {
    let large = format!(r#"{{"unrelated":"{}","#, "x".repeat(1024 * 1024));
    verify_recipient_choices(
        cx,
        &(large + &READY[1..]),
        &["phone", "a", "c", " raw "],
        false,
        true,
    );
}

#[gpui::test]
fn flux_recipient_choices_stay_distinct_with_literal_codes_and_after_elision(
    cx: &mut gpui::TestAppContext,
) {
    let literal_name = r#"{"devices":[
        {"id":"a","name":"mac","paired":true,"online":true},
        {"id":"c","name":"mac","paired":true,"online":true},
        {"id":"d","name":"[e40c292c] mac","paired":true,"online":true}
    ]}"#;
    let literal_code = r#"{"devices":[
        {"id":"a","name":"","paired":true,"online":true},
        {"id":"b","name":"[e40c292c]","paired":true,"online":true}
    ]}"#;
    let prefix = "W".repeat(100);
    let shared_prefix = format!(
        r#"{{"devices":[
            {{"id":"a","name":"{prefix}A","paired":true,"online":true}},
            {{"id":"b","name":"{prefix}B","paired":true,"online":true}}
        ]}}"#
    );
    verify_recipient_choices(cx, literal_name, &["a", "c", "d"], false, false);
    verify_recipient_choices(cx, literal_code, &["a", "b"], false, false);
    verify_recipient_choices(cx, &shared_prefix, &["a", "b"], true, false);
}

fn verify_recipient_choices(
    cx: &mut gpui::TestAppContext,
    status: &str,
    ids: &[&str],
    narrow: bool,
    check_failure: bool,
) {
    let root = Root::new();
    std::fs::write(root.0.join("flux-cli.status"), status).unwrap();
    let program = root.script("flux-cli",
        "#!/bin/sh\ncase \"$1\" in\nstatus) test \"$2\" = --json && cat \"$0.status\";;\n--device=*) printf '%s\\n' \"$@\" > \"$0.args\"; head -c 5242880 /dev/zero; test ! -f \"$0.fail\";;\n*) exit 6;;\nesac\n"
    );
    let (backend, _) = Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(cx, |shell, window, cx| {
        let actions = shell.menu.providers.sides[0].menu_opened(
            &Pipe,
            &facts(&program),
            Some(&states(true, false)),
            &[],
            0,
        );
        shell.provider_actions(0, actions, window, cx);
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while shell.read_with(cx, |shell, _| shell.menu.providers.sides[0].flux.checking()) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let peers = shell.read_with(cx, |shell, _| {
        shell.menu.providers.sides[0].flux.status.peers.clone()
    });
    assert_eq!(peers.len(), ids.len());
    let row = listing_entries(&Context {
        has_row: true,
        row_is_file: true,
        flux_installed: true,
        flux_peers: peers.clone(),
        ..Context::default()
    })
    .into_iter()
    .find(|row| row.id == "flux")
    .expect("Flux row");
    let mut labels = HashSet::new();
    let cases = ids
        .iter()
        .map(|&id| (id, false))
        .chain(check_failure.then_some((ids[0], true)));
    for (id, fail) in cases {
        let peer = peers.iter().find(|peer| peer.id == id).expect("recipient");
        let label = peer.display_label();
        let expected = if fail {
            format!("Could not send to {label} via Flux")
        } else {
            format!("Queued for {label} via Flux")
        };
        if fail {
            std::fs::write(root.0.join("flux-cli.fail"), "").unwrap();
        }
        shell.update_in(cx, |shell, window, cx| {
            let typeface = Typeface::omarchy_default();
            let env = Env {
                catalog: &shell.locale.catalog,
                preset: "default",
                key_hints: true,
                typeface: &typeface,
                inset: 4.,
            };
            let (leaf, painted) = choose_recipient(&row, id, narrow, &env, window);
            assert_eq!(leaf, id);
            if !fail {
                assert!(labels.insert(painted.clone()), "duplicate label {painted}");
            }
            let paths = ["/some/a file".into(), "/some/directory/".into()];
            let actions =
                shell.menu.providers.sides[0].send_flux(&leaf, &paths, &shell.locale.catalog);
            shell.provider_actions(0, actions, window, cx);
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            let matches = shell.update_in(cx, |shell, _, cx| {
                shell.status_messages(cx, |messages, _| messages.shown().text == expected)
            });
            if matches {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "missing transfer feedback: {expected}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            std::fs::read_to_string(root.0.join("flux-cli.args")).unwrap(),
            format!("--device={id}\nsend\n/some/a file\n/some/directory/\n")
        );
    }
}

fn choose_recipient(
    row: &Entry,
    id: &str,
    narrow: bool,
    env: &Env,
    window: &gpui::Window,
) -> (String, String) {
    let mut menu = Menu::default();
    menu.open(
        Face::File,
        vec![row.clone()],
        (20., 20.),
        Rect {
            x: 0.,
            y: 0.,
            w: if narrow { 200. } else { 500. },
            h: 400.,
        },
        "selection",
        env,
        window,
    );
    assert_eq!(
        menu.act("menuRight", None, "selection", env, window),
        Outcome::Redraw
    );
    let flyout = &menu.flyout.as_ref().expect("Flux flyout").card;
    let index = flyout
        .entries
        .iter()
        .position(|entry| entry.id == id)
        .unwrap();
    let line = &flyout.built.lines[index];
    let painted = line.painted_label().unwrap().text.clone();
    if narrow {
        assert!(painted.ends_with('\u{2026}'), "{painted}");
        assert_eq!(painted.find(']'), Some(9), "{painted}");
    } else {
        assert_eq!(painted, line.label.as_ref().unwrap().text);
    }
    for _ in 0..index {
        assert_eq!(
            menu.act("cursorDown", None, "selection", env, window),
            Outcome::Redraw
        );
    }
    let Outcome::Fire { action, leaf } = menu.act("open", None, "selection", env, window) else {
        panic!("Flux row should dispatch");
    };
    assert_eq!(action, row.action);
    (leaf, painted)
}
