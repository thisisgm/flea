//! An installed provider must finish its fresh status before the cached peer can be chosen.
use super::*;
use crate::g2::device_rail::bfx_net_tests::Root;
use std::time::{Duration, Instant};

#[gpui::test]
fn uish_def1_provider_choice_waits_for_fresh_status_of_an_installed_peer(cx: &mut TestAppContext) {
    for (outside, remains) in [(true, false), (true, true), (false, true)] {
        let root = Root::new();
        let status = if remains {
            READY
        } else {
            r#"{"BackendState":"Running","Self":{"Capabilities":["https://tailscale.com/cap/file-sharing"]},"Peer":{}}"#
        };
        let command = root.script(
            "tailscale",
            &format!("#!/bin/sh\ntouch \"$0.started\"\nprintf '%s' '{status}'\n"),
        );
        let (shell, mut cx, mut lines, id) = warm_at(cx, outside);
        choose(&shell, &mut cx);
        let asked = drain(&mut lines);
        assert_eq!(with(&asked, "\"c\":\"formats\"").len(), 1);
        feed(
            &shell,
            &mut cx,
            0,
            &format!(
                r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"taildrop":{{"installed":true,"command":"{command}"}},"taildropSend":{{"installed":true,"command":"/fixture/send"}}}}}}"#
            ),
        );
        assert!(
            shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0]
                .row_on(Role::Tailscale))
        );
        let held = super::state_tests::state(&shell, &mut cx);
        assert_eq!(
            held.get("taildrop")
                .unwrap()
                .get("checking")
                .and_then(Json::as_bool),
            Some(true)
        );
        assert!(
            pending(&shell, &mut cx),
            "installed provider status must keep activation pending"
        );
        assert!(with(&drain(&mut lines), "\"op\":\"validate\"").is_empty());

        let deadline = Instant::now() + Duration::from_secs(3);
        while shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0].td_checking) {
            cx.run_until_parked();
            assert!(
                Instant::now() < deadline,
                "fresh status helper did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(root.0.join("tailscale.started").is_file());
        let after = drain(&mut lines);
        assert_eq!(
            with(&after, "\"op\":\"validate\"").len(),
            usize::from(remains),
            "only a peer retained by fresh status can reach file validation: {after:?}"
        );
        if remains {
            let request = with(&after, "\"op\":\"validate\"").pop().unwrap();
            assert_eq!(
                flea::json::field_str(&request, "action").as_deref(),
                Some(if outside {
                    "taildrop:old"
                } else {
                    "plugin-send:flea.tailscale:old"
                }),
                "the built-in plugin must keep its captured cursor or marked group"
            );
        }
        if !remains {
            assert!(
                shell.read_with(&cx, |shell, _| shell.menu.providers.sides[0]
                    .peers_for(Role::Tailscale)
                    .is_empty())
            );
            assert!(!pending(&shell, &mut cx));
            assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));
        }
    }
}

#[test]
fn uish_def1_validation_choice_keeps_each_builtin_target_rule() {
    use crate::g2::plugins::menu::validation_choice;
    let tailscale = format!("plugin-send:{}", Role::Tailscale.plugin_id());
    let airdrop = format!("plugin-send:{}", Role::AirDrop.plugin_id());
    assert_eq!(
        validation_choice(&tailscale, "peer", false),
        "taildrop:peer"
    );
    assert_eq!(
        validation_choice(&tailscale, "peer", true),
        format!("{tailscale}:peer")
    );
    for inside in [false, true] {
        assert_eq!(
            validation_choice(&airdrop, "phone", inside),
            "airdrop:phone"
        );
        assert_eq!(validation_choice("sharelink", "", inside), "sharelink");
    }
}

#[gpui::test]
fn flux_revalidates_pairing_before_requesting_the_captured_selection(cx: &mut TestAppContext) {
    const ACTION: &str = "plugin-send:flea.flux";
    const PAIRED: &str =
        r#"{"devices":[{"id":"phone","paired":true,"online":false,"name":"Phone"}]}"#;
    const UNPAIRED: &str =
        r#"{"devices":[{"id":"phone","paired":false,"online":true,"name":"Phone"}]}"#;
    let root = Root::new();
    for (live, status) in [(true, PAIRED), (false, UNPAIRED)] {
        let program = root.script(
            if live { "paired" } else { "unpaired" },
            &format!("#!/bin/sh\ntest \"$*\" = 'status --json' && printf '%s' '{status}'\n"),
        );
        let (shell, mut cx, mut lines, id) = warm_at(cx, false);
        shell.update_in(&mut cx, |shell, window, cx| {
            let states = shell.declared_provider_states();
            let facts = flea::ui_logic_send_share::providers::Facts {
                installed: vec![Role::Flux],
                flux_command: program.clone(),
                ..Default::default()
            };
            let sender = &mut shell.menu.providers.sides[0];
            let actions = sender.menu_opened(&NoWire, &facts, Some(&states), &[], 0);
            for action in actions {
                if let crate::g2::send_share::seams::Action::Run(
                    crate::g2::send_share::seams::RunKind::FluxStatus(generation),
                    _,
                ) = action
                {
                    assert_eq!(
                        sender.flux_done(
                            generation,
                            flea::ui_logic_send_share::flux::status(PAIRED, 0, ""),
                        ),
                        Some(Vec::new())
                    );
                }
            }
            let rows = shell.menu_choice_entries(ACTION, "phone");
            let row = rows
                .iter()
                .find(|row| row.id == "flux")
                .expect("Flux menu row");
            assert_eq!(row.action, ACTION);
            let peer = &row.submenu.as_ref().unwrap()[0];
            assert_eq!(
                peer.hint,
                Some(flea::ui_logic_context_menus::Text::Key(
                    "send.providers.flux_offline"
                ))
            );
            assert!(
                !peer.disabled,
                "paired offline devices can receive queued files"
            );
            shell.menu_outcome(
                Outcome::Fire {
                    action: ACTION.into(),
                    leaf: "phone".into(),
                },
                window,
                cx,
            );
        });
        assert_eq!(with(&drain(&mut lines), "\"c\":\"formats\"").len(), 1);
        feed(
            &shell,
            &mut cx,
            0,
            &format!(
                r#"{{"t":"formats","id":{id},"archive":[],"providers":{{"flux":{{"installed":true,"command":"{program}"}}}}}}"#
            ),
        );
        assert!(with(&drain(&mut lines), "\"op\":\"validate\"").is_empty());
        let deadline = Instant::now() + Duration::from_secs(3);
        while pending(&shell, &mut cx)
            && shell.read_with(&cx, |shell, _| {
                shell.menu.providers.sides[0].flux.checking()
            })
        {
            cx.run_until_parked();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let lines = drain(&mut lines);
        let validation = with(&lines, "\"op\":\"validate\"");
        assert_eq!(validation.len(), usize::from(live), "{lines:?}");
        if live {
            assert_eq!(
                flea::json::field_str(&validation[0], "action").as_deref(),
                Some("flux:phone")
            );
        }
    }
}
