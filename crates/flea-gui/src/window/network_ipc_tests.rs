//! The network card and NETWORK rail readers answer through the live shell's IPC dispatch, read from the painted card.
use super::*;
use crate::g2::network_shares::view::NetworkView;
use crate::ipc::server;
use flea::ipc::wire;
use gpui::{point, px, size, Modifiers};

#[path = "network_cohesion_tests.rs"]
mod cohesion;

fn call(shell: &Entity<Shell>, name: &str, args: &[&str], cx: &mut VisualTestContext) -> String {
    let (answer, receiver) = std::sync::mpsc::sync_channel(1);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.ipc(
                server::Event::Call {
                    request: wire::Request::Call {
                        target: "flea".into(),
                        function: name.into(),
                        arguments: args.iter().map(|v| (*v).into()).collect(),
                    },
                    answer,
                },
                window,
                cx,
            )
        })
    });
    let reply = receiver.try_recv().expect("a synchronous IPC answer").reply;
    assert_eq!(reply.code, 0, "{name} is served, not refused: {reply:?}");
    reply.stdout.trim_end_matches('\n').to_string()
}

fn numbers(text: &str) -> Vec<f32> {
    text.split([' ', '|'])
        .map(|value| value.parse::<f32>().expect("a number"))
        .collect()
}

fn card(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<NetworkView> {
    cx.update(|_, cx| {
        let network = shell.read(cx).rail.as_ref().unwrap().network.as_ref();
        network
            .expect("the first frame built the network join")
            .card
            .clone()
    })
}

fn click(centre: &str, cx: &mut VisualTestContext) {
    let at = numbers(centre);
    cx.simulate_click(point(px(at[0]), px(at[1])), Modifiers::none());
    frame(cx);
}

#[gpui::test]
fn smbpath_incomplete_address_opens_a_failed_card_from_the_path_bar(cx: &mut TestAppContext) {
    for uri in ["smb://", "smb:///share", "sftp://", "ftp://"] {
        let recorder = Rc::new(Recorder::default());
        let (shell, mut cx, mut lines) = open(recorder.clone(), cx);
        cx.simulate_resize(size(px(1100.), px(700.)));
        frame(&mut cx);
        drain(&mut lines[0]);
        drain(&mut lines[1]);
        cx.simulate_keystrokes("ctrl-l ctrl-a");
        cx.simulate_input(uri);
        cx.simulate_keystrokes("enter");
        frame(&mut cx);
        if let Some(at) = recorder.mounts().last() {
            recorder.answer(*at, 1, "");
            cx.run_until_parked_with_frame();
            let at = *recorder
                .find("info")
                .last()
                .expect("the mount asks for its folder");
            recorder.answer(at, 1, "");
            frame(&mut cx);
        }
        assert!(
            !call(&shell, "networkCardRect", &[], &mut cx).is_empty(),
            "{uri}: the failed address opens its repair card"
        );
        let expected = shell.read_with(&cx, |shell, _| shell.locale.catalog.tr("network.refused"));
        assert_eq!(
            call(&shell, "networkStatus", &[], &mut cx),
            expected,
            "{uri}"
        );
        assert_eq!(
            call(&shell, "networkResult", &[], &mut cx),
            "failed",
            "{uri}"
        );
        assert_eq!(call(&shell, "pathBarOpen", &[], &mut cx), "false");
        assert_eq!(
            call(&shell, "statusPrimary", &[], &mut cx),
            "",
            "{uri}: the footer waits while the repair card is open"
        );
        assert_eq!(call(&shell, "statusError", &[], &mut cx), "false");
        assert_eq!(recorder.mounts().len(), 1, "one connection attempt");
        assert!(drain(&mut lines[0])
            .iter()
            .all(|line| !line.contains("\"c\":\"list\"")));
        shell.read_with(&cx, |shell, _| {
            for host in shell.panes.iter().flatten() {
                assert_eq!(host.pane.place(), "/files");
                assert_eq!(
                    host.nav.counters.lists, 0,
                    "a network address never lists locally"
                );
            }
        });
        let view = card(&shell, &mut cx);
        view.read_with(&cx, |card, _| {
            assert!(card.model.retry && card.model.failed_connect);
            assert!(card.model.form.host.is_empty());
            assert!(
                !card.model.save_new,
                "repairing a typed address never saves it"
            );
        });
        cx.simulate_keystrokes("escape");
        frame(&mut cx);
        assert_eq!(
            call(&shell, "statusPrimary", &[], &mut cx),
            expected,
            "{uri}"
        );
        assert_eq!(call(&shell, "statusError", &[], &mut cx), "true");
    }
}

#[gpui::test]
fn smbpath_complete_address_opens_only_the_pane_that_typed_it(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, mut lines) = open(recorder.clone(), cx);
    shell.update(&mut cx, |shell, cx| shell.focus_pane(1, cx));
    frame(&mut cx);
    drain(&mut lines[0]);
    drain(&mut lines[1]);
    cx.simulate_keystrokes("ctrl-l ctrl-a");
    cx.simulate_input("sftp://user@host/folder");
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    assert_eq!(recorder.mounts().len(), 1);
    answer_mount(&recorder, "/fixture/mnt", &mut cx);
    assert!(drain(&mut lines[0])
        .iter()
        .all(|line| !line.contains("\"c\":\"list\"")));
    let asked = drain(&mut lines[1]);
    assert!(
        asked.iter().any(|line| line.contains("/fixture/mnt")),
        "{asked:?}"
    );
}

#[gpui::test]
fn smbpath_unavailable_network_owner_paints_the_footer(cx: &mut TestAppContext) {
    let (shell, mut cx) = crate::window::u07_tests::open(cx);
    cx.simulate_keystrokes("ctrl-l ctrl-a");
    cx.simulate_input("smb://");
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    let expected = shell.read_with(&cx, |shell, _| {
        shell.locale.catalog.tr("path.network_unavailable")
    });
    assert_eq!(call(&shell, "statusPrimary", &[], &mut cx), expected);
    assert_eq!(call(&shell, "statusError", &[], &mut cx), "true");
}

#[gpui::test]
fn m9_net_ipc_card_readers_read_the_open_card_and_its_painted_frame(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = open(Rc::new(Recorder::default()), cx);
    cx.simulate_resize(size(px(1100.), px(700.)));
    frame(&mut cx);
    for name in [
        "networkUri",
        "networkCardRect",
        "networkFocusState",
        "networkFields",
    ] {
        assert_eq!(
            call(&shell, name, &[], &mut cx),
            "",
            "a shut card reads empty"
        );
    }
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.network_add(0, window, cx)));
    frame(&mut cx);
    let view = card(&shell, &mut cx);
    let word = |cx: &mut VisualTestContext, pick: fn(&NetworkView) -> &String| {
        cx.update(|_, cx| pick(view.read(cx)).clone())
    };
    assert_eq!(call(&shell, "networkProtocol", &[], &mut cx), "SMB");
    assert_eq!(call(&shell, "networkPort", &[], &mut cx), "445");
    assert_eq!(call(&shell, "networkPathLabel", &[], &mut cx), "Share");
    assert_eq!(
        call(&shell, "networkFields", &[], &mut cx),
        "Label|Host|Port|Share|Domain|Username|Password"
    );
    assert_eq!(call(&shell, "networkFocus", &[], &mut cx), "Host");
    let title = word(&mut cx, |card| &card.words.title);
    assert!(!title.is_empty() && title != "network.title");
    assert_eq!(
        call(&shell, "networkTitle", &[], &mut cx),
        title,
        "the drawn title"
    );
    let connect = word(&mut cx, |card| &card.words.connect);
    assert_eq!(
        call(&shell, "networkAction", &[], &mut cx),
        connect,
        "the drawn default"
    );
    assert_eq!(
        call(&shell, "networkUri", &[], &mut cx),
        "",
        "no host builds no URI"
    );
    assert_eq!(call(&shell, "networkStatus", &[], &mut cx), "");
    assert_eq!(call(&shell, "networkNote", &[], &mut cx), "");
    let hint = word(&mut cx, |card| &card.words.password_hint);
    assert_eq!(call(&shell, "networkPasswordHint", &[], &mut cx), hint);
    assert_eq!(
        call(&shell, "networkPasswordState", &[], &mut cx),
        "masked|empty"
    );
    let state = call(&shell, "networkFocusState", &[], &mut cx);
    for part in ["\"inside\":true", "\"busy\":false", "\"field\":\"Host\""] {
        assert!(state.contains(part), "{part} in {state}");
    }
    let card_rect = numbers(&call(&shell, "networkCardRect", &[], &mut cx));
    let body = numbers(&call(&shell, "networkBodyRect", &[], &mut cx));
    assert_eq!(card_rect[2], 499., "the painted card width: {card_rect:?}");
    assert!(
        body[0] > card_rect[0]
            && body[1] > card_rect[1]
            && body[0] + body[2] < card_rect[0] + card_rect[2]
            && body[1] + body[3] < card_rect[1] + card_rect[3],
        "the body clip sits inside the card: {body:?} in {card_rect:?}"
    );
    assert_eq!(call(&shell, "networkDialogMetrics", &[], &mut cx), "16|12");
    assert_eq!(
        call(&shell, "networkDialogMetricTargets", &[], &mut cx),
        "16|12"
    );
    let widths = numbers(&call(&shell, "networkHostPortWidths", &[], &mut cx));
    assert!(widths[0] > 0. && widths[0] == widths[1], "{widths:?}");
    let scroll = numbers(&call(&shell, "networkScroll", &[], &mut cx));
    assert!(
        scroll[0] >= 0. && scroll[1] >= scroll[2] && scroll[2] > 0.,
        "{scroll:?}"
    );
    let eye = numbers(&call(&shell, "networkPasswordEyeCentre", &[], &mut cx));
    assert_eq!(eye.len(), 2);
    click(
        &call(&shell, "networkChipCentre", &["SFTP"], &mut cx),
        &mut cx,
    );
    assert_eq!(
        call(&shell, "networkProtocol", &[], &mut cx),
        "SFTP",
        "a press at the chip centre picks it"
    );
    assert_eq!(call(&shell, "networkPort", &[], &mut cx), "22");
    assert_eq!(call(&shell, "networkPathLabel", &[], &mut cx), "Path");
    assert_eq!(
        call(&shell, "networkFields", &[], &mut cx),
        "Label|Host|Port|Path|Username|Password"
    );
    assert_eq!(
        call(&shell, "networkFocus", &[], &mut cx),
        "Host",
        "a pointer protocol change preserves the active Host field"
    );
    click(
        &call(&shell, "networkChipCentre", &["NFS"], &mut cx),
        &mut cx,
    );
    assert_eq!(
        call(&shell, "networkFields", &[], &mut cx),
        "Label|Host|Port|Export"
    );
    assert_eq!(call(&shell, "networkPasswordHint", &[], &mut cx), "");
    assert_eq!(call(&shell, "networkPasswordEyeCentre", &[], &mut cx), "");
    let note = word(&mut cx, |card| &card.words.nfs_hint);
    assert!(!note.is_empty());
    assert_eq!(call(&shell, "networkNote", &[], &mut cx), note);
    cx.update(|_, cx| {
        view.update(cx, |card, cx| {
            card.model.form.host = "nas.local".into();
            card.changed(cx)
        })
    });
    frame(&mut cx);
    assert!(call(&shell, "networkUri", &[], &mut cx).starts_with("nfs://nas.local"));
    cx.update(|_, cx| view.update(cx, |card, cx| card.close(cx)));
    frame(&mut cx);
    assert_eq!(
        call(&shell, "networkProtocol", &[], &mut cx),
        "",
        "a closed card reads empty"
    );
    assert_eq!(call(&shell, "networkChipCentre", &["SMB"], &mut cx), "");
}

#[gpui::test]
fn m9_net_ipc_rail_readers_read_the_network_rows_and_the_plus(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    assert_eq!(call(&shell, "networkBuilt", &[], &mut cx), "false");
    assert_eq!(call(&shell, "networkEntries", &[], &mut cx), "");
    assert_eq!(
        call(&shell, "networkMarkGeometry", &[], &mut cx),
        "",
        "no NETWORK row, no dot"
    );
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.network_publish(Some(vec![share()]), cx)
        })
    });
    frame(&mut cx);
    assert_eq!(
        call(&shell, "networkEntries", &[], &mut cx),
        "NAS|network|share|false"
    );
    let first = cx.update(|_, cx| {
        let producer = shell.read(cx).rail.as_ref().unwrap().places.read(cx);
        producer
            .entries()
            .iter()
            .position(|entry| entry.group == Group::Network)
            .unwrap()
    });
    assert_eq!(
        call(&shell, "networkStartIndex", &[], &mut cx),
        first.to_string()
    );
    let geometry = call(&shell, "networkMarkGeometry", &[], &mut cx);
    let boxes: Vec<Vec<f32>> = geometry.split('|').map(numbers).collect();
    assert_eq!(boxes.len(), 3, "{geometry}");
    assert_eq!(
        boxes[0][2], boxes[1][2],
        "the press box centres on the ink: {geometry}"
    );
    assert!(
        boxes[1][1] >= 24.,
        "the press box meets the hit minimum: {geometry}"
    );
    let centre = numbers(&call(&shell, "networkMarkCentre", &[], &mut cx));
    assert!(
        (centre[0] - boxes[1][2]).abs() <= 0.5,
        "{centre:?} {geometry}"
    );
    assert_eq!(
        call(&shell, "networkBuilt", &[], &mut cx),
        "false",
        "a direct publish is not a listing"
    );
    cx.update(|_, cx| shell.update(cx, |shell, cx| shell.network_list(cx)));
    cx.run_until_parked();
    let listing = *recorder
        .find("-li")
        .last()
        .expect("a re-list runs gio mount -li");
    recorder.answer(listing, 0, "");
    cx.run_until_parked();
    frame(&mut cx);
    assert_eq!(
        call(&shell, "networkBuilt", &[], &mut cx),
        "true",
        "a listing and a mountinfo read build the group"
    );
}

#[path = "network_ipc_tests_dialog_routes.rs"]
mod dialog_routes;

#[path = "network_cards_tests.rs"]
mod cards_tests;
