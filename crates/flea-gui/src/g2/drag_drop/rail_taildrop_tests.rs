//! A listing row dragged onto a Tailnet machine, through the real pointer path into the mounted rail.
use super::{
    mounted_tests::{centre, frame, open, Root},
    rail_drop_tests::{cue, hold, rail, rail_centre},
    Lift,
};
use crate::{
    g2::{
        plugins::tailnet::Peer,
        send_share::{Sends, TaildropSender},
    },
    list::bench,
    state::Shell,
};
use flea::{
    ui_logic_drag_drop::Marker,
    ui_logic_plugin_settings::builtin::TAILSCALE,
    ui_logic_rail_places::{
        order::{Heading, RailSection},
        rail::{Kind, RailEntry},
    },
};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, WindowHandle};
use std::sync::{Arc, Mutex};

const ALPHA: usize = 0;
const FILE: usize = 1;
const NAS: usize = 0;
const TOWER: usize = 1;
const LAPTOP: usize = 2;

fn peer(id: &str, label: &str, online: bool, taildrop: &str) -> Peer {
    Peer {
        id: id.into(),
        label: label.into(),
        online,
        taildrop: taildrop.into(),
        ..Peer::default()
    }
}

// The rail holds one machine that takes files, one that does not, and one that is offline.
fn machines(
    cx: &mut TestAppContext,
    handle: WindowHandle<Shell>,
    sender: fn(&[String], &Sends) -> bool,
) {
    rail(cx, handle, "/home");
    let peers = [
        peer("n1", "nas", true, "nas.tail.ts.net"),
        peer("n2", "tower", true, ""),
        peer("n3", "laptop", false, "laptop.tail.ts.net"),
    ];
    let rows = peers.iter().map(|peer| RailEntry {
        kind: Kind::PluginRow,
        id: peer.id.clone(),
        section: TAILSCALE.into(),
        label: peer.label.clone(),
        uri: format!("sftp://{}/", peer.label),
        glyph: "server",
        ..RailEntry::default()
    });
    let section = RailSection {
        heading: Heading::Plugin("Tailnet".into()),
        rows: rows.collect(),
    };
    let held = peers.iter().map(|peer| (peer.id.clone(), peer.clone()));
    let held = Arc::new(held.collect());
    handle
        .update(cx, |shell, _, cx| {
            shell.plugins.tailnet = held;
            shell.plugins.taildrop = TaildropSender(sender);
            let places = shell.rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| places.replace_sections(vec![section], cx));
        })
        .unwrap();
    frame(cx, handle);
}

// Holds a listing row over a machine and reads the cue, then releases it there.
fn release(
    name: &str,
    row: usize,
    machine: usize,
    sender: fn(&[String], &Sends) -> bool,
) -> (Option<(usize, String)>, Vec<String>, String) {
    let root = Root::new(name);
    let mut cx = bench::real_cx();
    let (handle, mut lines) = open(&mut cx, root.src());
    frame(&mut cx, handle);
    machines(&mut cx, handle, sender);
    let from = centre(&mut cx, handle, row);
    let to = rail_centre(&mut cx, handle, machine);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    hold(&mut vcx, from, to, Modifiers::default());
    let (target, said) = cue(&mut vcx, handle);
    vcx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    // The send answers from a thread of its own.
    vcx.executor().allow_parking();
    let status = |vcx: &mut VisualTestContext| {
        handle
            .update(vcx, |shell, _, _| {
                shell.panes[0].as_ref().unwrap().status.to_string()
            })
            .unwrap()
    };
    for _ in 0..200 {
        vcx.run_until_parked();
        let now = status(&mut vcx);
        if now.starts_with("Sent") || now.contains("not") || target.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let sent = super::mounted_tests::drain(&mut lines);
    assert!(
        !sent.iter().any(|line| line.contains(r#""c":"transfer""#)),
        "a machine is no folder to move into: {sent:?}"
    );
    let status = status(&mut vcx);
    (target, said, status)
}

#[test]
fn taildrop_file_released_on_an_online_machine_is_sent_to_it() {
    static SENT: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
    let (target, said, status) = release("taildrop-sent", FILE, NAS, |argv, _| {
        SENT.lock().unwrap().push(argv.to_vec());
        true
    });
    assert_eq!(target, Some((NAS, "send here".to_owned())));
    assert_eq!(said, ["Send to nas via Taildrop"]);
    let calls = SENT.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][..2], ["flea-taildrop-send", "nas.tail.ts.net"]);
    assert_eq!(calls[0].len(), 3);
    assert!(calls[0][2].ends_with("/src/b.txt"), "{calls:?}");
    assert_eq!(status, "Sent b.txt to nas.");
}

#[test]
fn taildrop_send_that_fails_says_so() {
    let (target, _, status) = release("taildrop-failed", FILE, NAS, |_, _| false);
    assert!(target.is_some());
    assert!(
        status.contains("b.txt") && status.contains("nas"),
        "{status}"
    );
    assert!(!status.starts_with("Sent"), "{status}");
}

#[test]
fn taildrop_release_on_a_machine_that_has_just_left_says_so() {
    let root = Root::new("taildrop-gone");
    let mut cx = bench::real_cx();
    let (handle, _lines) = open(&mut cx, root.src());
    frame(&mut cx, handle);
    machines(&mut cx, handle, |_, _| panic!("nothing is sent"));
    for id in ["n9", "n3"] {
        let said = handle.update(&mut cx, |shell, _, cx| {
            let lift = Lift {
                side: 0,
                listing: 1,
                rows: vec![FILE],
                paths: Some(vec!["/src/b.txt".into()]),
                marker: Marker::parse("me\n1\nmove\n%2Fsrc\n42\n1\n0\n7").unwrap(),
                origin: (0., 0.),
                serial: 1,
                left: true,
            };
            shell.taildrop_lift(0, id, lift, cx);
            shell.panes[0].as_ref().unwrap().status.to_string()
        });
        let gone = "That Taildrop peer is no longer available.";
        assert_eq!(said.unwrap(), gone, "{id}");
    }
}

#[test]
fn taildrop_refuses_a_folder_an_offline_machine_and_one_that_takes_no_files() {
    static SENT: Mutex<usize> = Mutex::new(0);
    for (name, row, machine) in [
        ("taildrop-folder", ALPHA, NAS),
        ("taildrop-none", FILE, TOWER),
        ("taildrop-offline", FILE, LAPTOP),
    ] {
        let (target, said, _) = release(name, row, machine, |_, _| {
            *SENT.lock().unwrap() += 1;
            true
        });
        assert_eq!(target, None, "{name}");
        assert!(
            !said.iter().any(|line| line.contains("Taildrop")),
            "{said:?}"
        );
    }
    assert_eq!(*SENT.lock().unwrap(), 0);
}
