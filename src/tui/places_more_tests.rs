use super::*;
use crate::tui::{input::Pointer, render};

fn pointer_key(x: usize, y: usize, motion: bool) -> Key {
    Key {
        name: String::new(),
        text: String::new(),
        mods: String::new(),
        pointer: Some(Pointer {
            button: 0,
            x,
            y,
            released: false,
            motion,
        }),
    }
}

#[test]
fn local_gtk_bookmarks_fallback_when_saved_favorites_are_absent() {
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/alice")),
        user_dirs: "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n".into(),
        bookmarks: concat!(
            "file:///home/alice/Downloads Downloads\n",
            "file:///srv/work Work\n",
            "file:///srv/work Duplicate\n",
            "file:///tmp/bad%00x Bad\n",
            "file://otherbox/srv/x Remote\n",
            "smb://nas.local/media Media\n",
        )
        .into(),
        ..Snapshot::default()
    };
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &Json::Null);
    open_with_snapshot(&mut m, Json::Null, snap.clone());
    let favs: Vec<_> = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.section == Section::Favorites)
        .collect();
    assert_eq!(favs.len(), 1);
    assert_eq!(favs[0].label, "Work");
    assert_eq!(favs[0].detail, "/srv/work");
    assert_eq!(favs[0].target, Target::Path(PathBuf::from("/srv/work")));

    let idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.section == Section::Favorites && e.label == "Work")
        .unwrap();
    m.places.open.as_mut().unwrap().cursor = idx;
    actions::key(&mut m, &Key::named("Return", ""), &map, &mut wire).unwrap();
    assert!(!m.places.is_open());
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(text(list_req, "path"), "/srv/work");

    // Saved ui.json favorites take precedence over legacy local GTK bookmarks.
    let saved =
        jsondoc::parse(r#"{"places":{"favourites":[{"label":"Saved","path":"/srv/saved"}]}}"#)
            .unwrap();
    let saved_entries = sources::collect(&to_lib_json(&saved), &snap);
    assert!(saved_entries
        .iter()
        .any(|e| e.section == Section::Favorites && e.label == "Saved"));
    assert!(!saved_entries
        .iter()
        .any(|e| e.section == Section::Favorites && e.label == "Work"));
    wire::finish(wire, reader);
}

#[test]
fn yazi_armed_prefix_dismisses_places_immediately_on_escape_and_q() {
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "yazi", &Json::Null);
    for dismiss in [Key::named("Escape", ""), Key::character('q', "")] {
        open_with_snapshot(&mut m, Json::Null, sample_snapshot());
        actions::key(&mut m, &Key::character('g', ""), &map, &mut wire).unwrap();
        assert_eq!(m.key_arm, "prefix:g");
        actions::key(&mut m, &dismiss, &map, &mut wire).unwrap();
        assert!(
            !m.places.is_open(),
            "yazi g + {:?} must close Places in one press",
            dismiss
        );
    }
    // Normal g sequences (g g) still jump to the first row and keep Places open.
    open_with_snapshot(&mut m, Json::Null, sample_snapshot());
    actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    assert_eq!(m.places.picker().unwrap().cursor, 1);
    actions::key(&mut m, &Key::character('g', ""), &map, &mut wire).unwrap();
    actions::key(&mut m, &Key::character('g', ""), &map, &mut wire).unwrap();
    assert!(m.places.is_open());
    assert_eq!(m.places.picker().unwrap().cursor, 0);
    wire::finish(wire, reader);
}

#[test]
fn hovering_top_visible_first_entry_of_section_does_not_shift_click_onto_heading() {
    let favs: Vec<String> = (0..10)
        .map(|i| format!(r#"{{"label":"Fav{i:02}","path":"/srv/f{i:02}"}}"#))
        .collect();
    let settings = jsondoc::parse(&format!(
        r#"{{"places":{{"favourites":[{}],"showDevices":false,"showNetwork":false}}}}"#,
        favs.join(",")
    ))
    .unwrap();
    let snap = Snapshot {
        home: Some(PathBuf::from("/home/alice")),
        downloads: sources::DownloadsProbe::Present,
        ..Snapshot::default()
    };
    let map = Map::load();
    let (mut wire, reader) = wire::echo_wire();
    let mut m = listing(&mut wire, "default", &settings);
    m.columns = 80;
    m.resize_body(render::body_height(12));
    open_with_snapshot(&mut m, settings, snap);

    let fav0_idx = m
        .places
        .picker()
        .unwrap()
        .entries
        .iter()
        .position(|e| e.section == Section::Favorites && e.label == "Fav00")
        .unwrap();
    let fav0_row = m
        .places
        .picker()
        .unwrap()
        .rows
        .iter()
        .position(|r| *r == Row::Entry(fav0_idx))
        .unwrap();
    assert!(matches!(
        m.places.picker().unwrap().rows.get(fav0_row - 1),
        Some(Row::Heading("places.heading.favorites"))
    ));

    while draw::card(&m, m.places.picker().unwrap()).top < fav0_row {
        actions::key(&mut m, &Key::character('j', ""), &map, &mut wire).unwrap();
    }
    let card_before = draw::card(&m, m.places.picker().unwrap());
    assert_eq!(card_before.top, fav0_row);
    assert_ne!(m.places.picker().unwrap().cursor, fav0_idx);

    let (x, y) = (card_before.left() + 3, card_before.y + 4);
    actions::key(&mut m, &pointer_key(x, y, true), &map, &mut wire).unwrap();
    assert_eq!(m.places.picker().unwrap().cursor, fav0_idx);
    assert_eq!(
        draw::card(&m, m.places.picker().unwrap()).top,
        fav0_row,
        "hovering top visible entry of a section must not scroll the heading under the pointer"
    );
    assert_eq!(
        draw::hit_entry(&m, m.places.picker().unwrap(), x, y),
        Some(fav0_idx)
    );

    actions::key(&mut m, &pointer_key(x, y, false), &map, &mut wire).unwrap();
    assert!(!m.places.is_open(), "click after hover must open the entry");
    let sent = drain(&mut wire);
    let list_req = sent.iter().find(|v| text(v, "c") == "list").unwrap();
    assert_eq!(text(list_req, "path"), "/srv/f00");
    wire::finish(wire, reader);
}
