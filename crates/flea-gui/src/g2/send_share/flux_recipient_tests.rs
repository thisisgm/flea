//! Exercise the built menu and worker with the same recipient IDs.
use super::{facts, states, Pipe};
use crate::backend::Backend;
use crate::g2::context_menus::{
    lines::Env,
    menu::{Face, Menu, Outcome},
};
use crate::g2::device_rail::bfx_net_tests::Root;
use crate::list::Typeface;
use crate::state::tests::shell_with;
use flea::ui_logic_context_menus::{
    build::{listing_entries, Context},
    fit::Rect,
    Entry,
};
use std::collections::HashSet;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(super) enum Labels<'a> {
    Whole,
    Elided,
    Codes(&'a [&'a str]),
    Disabled,
}

pub(super) fn verify_recipient_choices(
    cx: &mut gpui::TestAppContext,
    status: &str,
    ids: &[&str],
    (width, base): (f32, u32),
    labels_expected: Labels<'_>,
    check_failure: bool,
) {
    let root = Root::new();
    std::fs::write(root.0.join("flux-cli.status"), status).unwrap();
    let program = root.script("flux-cli",
        "#!/bin/sh\ncase \"$1\" in\nstatus) test \"$2\" = --json && cat \"$0.status\";;\n--device=*) printf '%s\\n' \"$@\" > \"$0.args\"; head -c 5242880 /dev/zero; test ! -f \"$0.fail\";;\n*) exit 6;;\nesac\n"
    );
    let (backend, _) = Backend::test_lines();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    shell.update_in(&mut cx, |shell, window, cx| {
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
    while shell.read_with(&cx, |shell, _| {
        shell.menu.providers.sides[0].flux.checking()
    }) {
        cx.run_until_parked();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let peers = shell.read_with(&cx, |shell, _| {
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
        .enumerate()
        .map(|(index, &id)| (index, id, false))
        .chain(check_failure.then_some((0, ids[0], true)));
    for (index, id, fail) in cases {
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
        let sent = shell.update_in(&mut cx, |shell, window, cx| {
            let typeface = Typeface::omarchy_default().at_base(base);
            let env = Env {
                catalog: &shell.locale.catalog,
                preset: "default",
                key_hints: true,
                typeface: &typeface,
                inset: 4.,
            };
            let Some((leaf, painted)) =
                choose_recipient(&row, id, width, labels_expected, index, &env, window)
            else {
                return false;
            };
            assert_eq!(leaf, id);
            if !fail {
                assert!(labels.insert(painted.clone()), "duplicate label {painted}");
            }
            let paths = ["/some/a file".into(), "/some/directory/".into()];
            let actions =
                shell.menu.providers.sides[0].send_flux(&leaf, &paths, &shell.locale.catalog);
            shell.provider_actions(0, actions, window, cx);
            true
        });
        if !sent {
            assert!(matches!(labels_expected, Labels::Disabled));
            cx.run_until_parked();
            assert!(!root.0.join("flux-cli.args").exists());
            continue;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            let matches = shell.update_in(&mut cx, |shell, _, cx| {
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
    width: f32,
    labels: Labels<'_>,
    expected_index: usize,
    env: &Env,
    window: &gpui::Window,
) -> Option<(String, String)> {
    let mut menu = Menu::default();
    menu.open(
        Face::File,
        vec![row.clone()],
        (20., 20.),
        Rect {
            x: 0.,
            y: 0.,
            w: width,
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
    let painted = line.painted_label().unwrap();
    let live = Some(std::slice::from_ref(row));
    match labels {
        Labels::Whole => assert_eq!(painted.text, line.label.as_ref().unwrap().text),
        Labels::Elided => {
            assert!(painted.text.ends_with('\u{2026}'), "{}", painted.text);
            assert_eq!(painted.text.find(']'), Some(9), "{}", painted.text);
        }
        Labels::Codes(codes) => {
            assert!(
                line.word.is_none(),
                "Offline still occupies the trailing column"
            );
            assert!(
                painted.text.starts_with(codes[expected_index]),
                "{}",
                painted.text
            );
            assert!(painted.width() <= line.label_room(flyout.frame.w - 2.));
        }
        Labels::Disabled => {
            assert!(line.disabled && flyout.entries[index].disabled);
            let x = flyout.frame.x + flyout.frame.w / 2.;
            let y = flyout.row_screen_top(index) + 2.;
            assert_eq!(
                menu.act("cursorDown", live, "selection", env, window),
                Outcome::Redraw
            );
            assert_eq!(
                menu.act("open", live, "selection", env, window),
                Outcome::Nothing
            );
            assert_eq!(
                menu.click(x, y, live, "selection", env, window),
                Outcome::Nothing
            );
            menu.flyout.as_mut().unwrap().card.cursor = Some(index);
            assert!(matches!(
                menu.act("open", live, "selection", env, window),
                Outcome::Refused(_)
            ));
            return None;
        }
    }
    let painted = painted.text.clone();
    for _ in 0..index {
        assert_eq!(
            menu.act("cursorDown", live, "selection", env, window),
            Outcome::Redraw
        );
    }
    let Outcome::Fire { action, leaf } = menu.act("open", live, "selection", env, window) else {
        panic!("Flux row should dispatch");
    };
    assert_eq!(action, row.action);
    Some((leaf, painted))
}
