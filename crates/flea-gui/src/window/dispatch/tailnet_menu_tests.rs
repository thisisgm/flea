//! The menu over a Tailnet machine, opened by a right click and by keys on the production Shell.
use super::super::menus_tests::{actions, choose, right_click, settle};
use crate::{
    g2::plugins::tailnet_fixture::{Tailnet, MACHINES},
    state::Shell,
    window::u07_tests::read,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::cell::RefCell;

thread_local! {
    static LAUNCHED: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
}

fn index(shell: &Entity<Shell>, label: &str, cx: &mut VisualTestContext) -> usize {
    let labels = read(shell, cx, "railLabels", &[]);
    labels.split('|').position(|name| name == label).unwrap()
}

// A window with the menu of the machine named `label` open.
fn menu(label: &str, cx: &mut TestAppContext) -> (Tailnet, Entity<Shell>, VisualTestContext) {
    let (tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
    shell.update(&mut cx, |shell, _| {
        LAUNCHED.with(|calls| calls.borrow_mut().clear());
        shell.opener[0].launch = |argv| {
            LAUNCHED.with(|calls| calls.borrow_mut().push(argv.to_vec()));
            (Some(0), String::new())
        };
    });
    settle(&mut cx);
    let at = index(&shell, label, &mut cx).to_string();
    let at = read(&shell, &mut cx, "railRowCentre", &[&at]);
    let xy: Vec<f32> = at.split_whitespace().map(|v| v.parse().unwrap()).collect();
    right_click(&mut cx, xy[0], xy[1]);
    settle(&mut cx);
    (tailnet, shell, cx)
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    super::super::test_shell::status(shell, cx)
}

fn copied(cx: &mut VisualTestContext) -> String {
    let item = cx.update(|_, cx| cx.read_clipboard(gpui::ClipboardKind::Standard));
    item.and_then(|item| item.text()).unwrap_or_default()
}

const ONLINE: [&str; 10] = [
    "tailnet.open",
    "tailnet.sftp",
    "tailnet.smb",
    "tailnet.ssh",
    "",
    "tailnet.copyIp",
    "tailnet.copyHost",
    "tailnet.favourite",
    "",
    "tailnet.refresh",
];

#[gpui::test]
fn tailnet_menu_offers_an_online_machine_every_row(cx: &mut TestAppContext) {
    let (_tailnet, shell, mut cx) = menu("nas", cx);
    assert_eq!(actions(&shell, &mut cx), ONLINE);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn tailnet_menu_opens_from_the_keyboard_and_escape_closes_it(cx: &mut TestAppContext) {
    for key in ["shift-f10", "menu"] {
        let (_tailnet, shell, mut cx) = Tailnet::open(MACHINES, cx);
        shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
        let at = index(&shell, "nas", &mut cx);
        shell.update(&mut cx, |shell, cx| {
            let places = shell.rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| places.set_cursor(at, cx));
        });
        settle(&mut cx);
        cx.simulate_keystrokes(key);
        settle(&mut cx);
        assert_eq!(actions(&shell, &mut cx), ONLINE, "{key}");
        cx.simulate_keystrokes("escape");
        settle(&mut cx);
        assert!(shell.read_with(&cx, |shell, _| shell.menu.captured.is_none()));
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn tailnet_menu_open_rows_mount_the_address_they_name(cx: &mut TestAppContext) {
    for (label, action, uri, vouched, opening) in [
        (
            "nas",
            "tailnet.open",
            "sftp://gm@nas.tail.ts.net/",
            true,
            vec![None, Some("n1".into())],
        ),
        (
            "nas",
            "tailnet.sftp",
            "sftp://gm@nas.tail.ts.net/",
            true,
            vec![None, None],
        ),
        (
            "nas",
            "tailnet.smb",
            "smb://nas.tail.ts.net/",
            false,
            vec![None],
        ),
        (
            "tower",
            "tailnet.sftp",
            "sftp://gm@tower.tail.ts.net/",
            true,
            vec![None, None],
        ),
    ] {
        let (mut tailnet, shell, mut cx) = menu(label, cx);
        choose(&shell, &mut cx, action);
        tailnet.pump(&mut cx);
        assert_eq!(tailnet.asked_opening, opening, "{label} {action}");
        let started = tailnet.mounting();
        let line = started.last().expect("a mount started");
        assert_eq!(line.last().unwrap(), uri, "{action}");
        let named = line.iter().any(|arg| arg == "--tailnet-identity");
        assert_eq!(named, vouched, "{action}: {line:?}");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn tailnet_menu_terminal_passes_the_target_as_one_argument(cx: &mut TestAppContext) {
    let (_tailnet, shell, mut cx) = menu("nas", cx);
    choose(&shell, &mut cx, "tailnet.ssh");
    let calls = LAUNCHED.with(|calls| calls.take());
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][1..], ["--terminal-ssh", "gm@nas.tail.ts.net"]);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn tailnet_menu_copies_the_address_and_the_host(cx: &mut TestAppContext) {
    for (action, text) in [
        ("tailnet.copyIp", "100.64.0.7"),
        ("tailnet.copyHost", "nas.tail.ts.net"),
    ] {
        let (_tailnet, shell, mut cx) = menu("nas", cx);
        choose(&shell, &mut cx, action);
        assert_eq!(copied(&mut cx), text);
        assert!(status(&shell, &mut cx).contains(text), "{action}");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn tailnet_menu_offline_machine_offers_no_connection_and_open_says_why(cx: &mut TestAppContext) {
    let (tailnet, shell, mut cx) = menu("laptop", cx);
    let rows = [
        "tailnet.open",
        "",
        "tailnet.copyIp",
        "tailnet.copyHost",
        "tailnet.favourite",
        "",
        "tailnet.refresh",
    ];
    assert_eq!(actions(&shell, &mut cx), rows);
    choose(&shell, &mut cx, "tailnet.open");
    assert_eq!(
        status(&shell, &mut cx),
        "laptop is offline on your Tailnet."
    );
    assert!(tailnet.mounting().is_empty());
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn tailnet_menu_refresh_asks_the_section_at_once(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = menu("nas", cx);
    tailnet.pump(&mut cx);
    let before = tailnet.asked.len();
    choose(&shell, &mut cx, "tailnet.refresh");
    tailnet.pump(&mut cx);
    assert_eq!(tailnet.asked.len(), before + 1);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn tailnet_menu_offline_open_cancels_a_waiting_sftp_open(cx: &mut TestAppContext) {
    let (mut tailnet, shell, mut cx) = menu("nas", cx);
    tailnet.hold = true;
    choose(&shell, &mut cx, "tailnet.open");
    tailnet.pump(&mut cx);
    let asked = *tailnet.asked.last().unwrap();
    assert!(tailnet.mounting().is_empty());

    let at = index(&shell, "laptop", &mut cx).to_string();
    let at = read(&shell, &mut cx, "railRowCentre", &[&at]);
    let xy: Vec<f32> = at.split_whitespace().map(|v| v.parse().unwrap()).collect();
    right_click(&mut cx, xy[0], xy[1]);
    settle(&mut cx);
    choose(&shell, &mut cx, "tailnet.open");
    assert_eq!(
        status(&shell, &mut cx),
        "laptop is offline on your Tailnet."
    );

    tailnet.reply(asked, MACHINES);
    tailnet.pump(&mut cx);
    settle(&mut cx);
    assert!(tailnet.mounting().is_empty(), "{:?}", tailnet.mounting());
    assert_eq!(
        status(&shell, &mut cx),
        "laptop is offline on your Tailnet."
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn tailnet_menu_adds_the_row_address_to_favorites(cx: &mut TestAppContext) {
    let (_tailnet, shell, mut cx) = menu("nas", cx);
    choose(&shell, &mut cx, "tailnet.favourite");
    let places = shell.read_with(&cx, |shell, _| {
        flea::jsondoc::render(shell.launch.settings.data.get("places").unwrap())
    });
    assert!(places.contains("sftp://gm@nas.tail.ts.net/"), "{places}");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
