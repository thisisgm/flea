use super::{
    builtins, checksums, cursor_id, go, labels, listing, opened, outcome, Card, Effect, Key,
    PluginsPage, Recorder,
};
use flea::ui_logic_plugin_settings::manifest::Invalid;
use flea::ui_logic_plugin_settings::pages::{Row, REMOVE_ID, UPDATE_ID};

#[test]
fn st2_gui_the_git_page_is_the_board_and_its_controls_send_the_set_requests() {
    let wire = Recorder::default();
    let mut plugins = builtins("{}");
    plugins.push(checksums(true, None));
    let mut page = opened(&wire, plugins);
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    assert_eq!(page.title(), "Checksums");
    assert_eq!(
        labels(&page),
        [
            "~Compute and verify a file's checksum from the file menu.",
            "#Checksums",
            "Sum",
            "Copy the sum to the clipboard",
            "#Access",
            "Reads the files you choose",
            "Runs sha256sum, sha1sum or md5sum",
            "#Source",
            "Installed from: github.com/mtorvik/flea-checksums",
            "Update",
            "Remove plugin",
        ]
    );
    assert_eq!(
        cursor_id(&page),
        "mtorvik.checksums:enabled",
        "the heading's switch is the first stop"
    );
    page.key(Key::Down, &wire);
    page.key(Key::Right, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"set","id":2,"plugin":"mtorvik.checksums","expectedIdentity":"checksums-copy","key":"sum","value":"sha1"}"#
    );
    page.key(Key::Left, &wire);
    assert_eq!(
        wire.lines.borrow().len(),
        2,
        "Left at the first value stays there"
    );
    page.pick(2, "md5", &wire);
    assert!(wire.last().ends_with(r#""key":"sum","value":"md5"}"#));
    page.key(Key::Down, &wire);
    page.key(Key::Space, &wire);
    assert!(wire.last().ends_with(r#""key":"copy","value":false}"#));
    page.key(Key::Up, &wire);
    page.key(Key::Up, &wire);
    page.key(Key::Space, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"disable","id":5,"plugin":"mtorvik.checksums","expectedIdentity":"checksums-copy"}"#,
        "the heading's switch is the plugin's enable"
    );
}

#[test]
fn st2_gui_update_checks_then_shows_the_version_or_could_not_check() {
    let wire = Recorder::default();
    let mut plugins = builtins("{}");
    plugins.push(checksums(true, None));
    let mut page = opened(&wire, plugins);
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    let value = |page: &PluginsPage| {
        page.rows()
            .iter()
            .find_map(|r| match r {
                Row::Action { id, value, .. } if id == UPDATE_ID => Some(value.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        value(&page),
        "Check",
        "nothing reaches the network when the page opens"
    );
    go(&mut page, &wire, UPDATE_ID);
    page.key(Key::Enter, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"update","id":2,"plugin":"mtorvik.checksums","expectedIdentity":"checksums-copy"}"#
    );
    assert_eq!(value(&page), "Checking");
    assert!(page.receive(&outcome(2, "update", "mtorvik.checksums", None, "0.2.0")));
    assert_eq!(value(&page), "Up to date · 0.2.0");
    page.key(Key::Enter, &wire);
    assert!(page.receive(&outcome(
        3,
        "update",
        "mtorvik.checksums",
        Some(Invalid::new("git", "origin")),
        ""
    )));
    assert_eq!(value(&page), "Could not check");
}

#[test]
fn st2_gui_remove_asks_first_then_returns_to_the_list() {
    let wire = Recorder::default();
    let mut plugins = builtins("{}");
    plugins.push(checksums(true, None));
    let mut page = opened(&wire, plugins);
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    go(&mut page, &wire, REMOVE_ID);
    let sent = wire.lines.borrow().len();
    page.key(Key::Enter, &wire);
    assert!(matches!(page.card(), Card::Remove { name, busy: false, .. } if name == "Checksums"));
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "Remove plugin asks before it removes"
    );
    page.key(Key::Tab, &wire);
    page.key(Key::Enter, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"remove","id":2,"plugin":"mtorvik.checksums","expectedIdentity":"checksums-copy"}"#
    );
    assert!(page.receive(&outcome(
        2,
        "remove",
        "mtorvik.checksums",
        Some(Invalid::new("busy", "mtorvik.checksums")),
        ""
    )));
    assert!(
        matches!(page.card(), Card::Remove { busy: false, error: Some(e), .. } if e == "Another change to mtorvik.checksums is still running")
    );
    page.key(Key::Enter, &wire);
    assert!(page.receive(&outcome(3, "remove", "mtorvik.checksums", None, "")));
    assert!(page.receive(&listing(3, builtins("{}"))));
    assert_eq!(
        (page.title().as_str(), labels(&page).len(), page.card()),
        (
            "Plugins",
            1 + flea::ui_logic_plugin_settings::builtin::BUILTINS.len(),
            &Card::None
        )
    );
}

#[test]
fn st2_gui_a_failed_plugin_keeps_its_row_word_and_page() {
    let wire = Recorder::default();
    let mut plugins = builtins("{}");
    plugins.push(checksums(
        true,
        Some(Invalid::new("start", "bin/flea-checksums")),
    ));
    let mut page = opened(&wire, plugins);
    assert_eq!(labels(&page).last().unwrap(), "Checksums (failed to start)");
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    assert_eq!(
        page.title(),
        "Checksums",
        "its chevron stays, so Enter still opens its page"
    );
    assert!(page.rows().contains(&Row::Failure {
        text: "bin/flea-checksums did not answer hello within five seconds".into()
    }));
    assert!(
        page.rows().iter().any(|r| r.id() == UPDATE_ID)
            && page.rows().iter().any(|r| r.id() == REMOVE_ID)
    );
}

#[test]
fn st2_gui_the_shelf_page_holds_its_rows_greyed_until_its_one_switch_is_on() {
    let wire = Recorder::default();
    let mut page = opened(&wire, builtins("{}"));
    go(&mut page, &wire, "flea.shelf");
    page.key(Key::Enter, &wire);
    assert_eq!(
        labels(&page),
        [
            "~Collect files from anywhere into one pile on the bar.",
            "#Shelf",
            "Show in bar",
            "Edge rail",
            "~Super+D opens it from anywhere once you add the bind from the README.",
            "Recent captures",
            "Show",
            "Recent downloads",
            "#Pinned",
            "#Access",
            "Reads the files you put on the shelf",
            "Adds the shelf to the desktop bar",
            "Watches your screenshot and recording folders",
        ]
    );
    let bar = page.rows().iter().position(|r| r.id() == "shelf.bar");
    let sent = wire.lines.borrow().len();
    page.toggle(bar.unwrap(), &wire);
    assert_eq!(wire.lines.borrow().len(), sent, "a greyed row does nothing");
    go(&mut page, &wire, "shelf.enabled");
    page.key(Key::Space, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"enable","id":2,"plugin":"flea.shelf","expectedIdentity":"builtin"}"#,
        "the SHELF heading's switch is the plugin's enable"
    );
    assert!(page.receive(&listing(
        2,
        builtins(r#"{"shelf":{"enabled":true,"downloads":true}}"#)
    )));
    assert_eq!(
        labels(&page)[labels(&page).len() - 2..],
        [
            "Watches your screenshot and recording folders",
            "Reads your Downloads folder",
        ],
        "Access names the download folder while Recent downloads is on"
    );
    go(&mut page, &wire, "shelf.rail");
    page.key(Key::Right, &wire);
    assert_eq!(
        wire.last(),
        r#"{"c":"plugins","op":"set","id":3,"plugin":"flea.shelf","expectedIdentity":"builtin","key":"rail","value":"left"}"#
    );
    go(&mut page, &wire, "pinFolder");
    assert_eq!(page.key(Key::Enter, &wire), Effect::PinFolder);
    page.key(Key::Escape, &wire);
    assert_eq!(cursor_id(&page), "flea.shelf");
}

#[test]
fn st2_gui_a_dead_backend_settles_every_busy_state() {
    let mut wire = Recorder::default();
    let mut plugins = builtins("{}");
    plugins.push(checksums(true, None));
    let mut page = opened(&wire, plugins);
    go(&mut page, &wire, "mtorvik.checksums");
    page.key(Key::Enter, &wire);
    go(&mut page, &wire, UPDATE_ID);
    page.key(Key::Enter, &wire);
    page.failed();
    assert!(page
        .rows()
        .iter()
        .any(|r| matches!(r, Row::Action { value, .. } if value == "Could not check")));
    assert!(
        !page.receive(&outcome(2, "update", "mtorvik.checksums", None, "0.2.0")),
        "nothing pending survives the backend"
    );
    page.key(Key::Escape, &wire);
    go(&mut page, &wire, "plugins.installed");
    page.key(Key::Enter, &wire);
    page.key(Key::Text("/x".into()), &wire);
    wire.dead = true;
    page.key(Key::Enter, &wire);
    assert!(
        matches!(page.card(), Card::Add(card) if !card.busy),
        "a request the backend never took leaves the card usable"
    );
}
