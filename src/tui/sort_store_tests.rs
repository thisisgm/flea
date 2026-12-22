use crate::{
    backend::testdir::TestDir,
    jsondoc,
    tui::{action_key_tests::listing, actions, wire},
    uistore::Store,
};

#[test]
fn new_sorts_are_session_orders_and_leave_shared_sort_settings_valid() {
    for action in [
        "sortBirth",
        "sortBirthReverse",
        "sortExtension",
        "sortRandom",
    ] {
        let root = TestDir::new("tui17-sort-store");
        let store = Store::at(&root.join("state"), &root.join("config"));
        assert!(store.file().is_absolute() && store.file().starts_with(root.path()));
        store
            .update(&jsondoc::parse(r#"{"sort":{"key":"size","reverse":false}}"#).unwrap())
            .unwrap();
        let (mut w, reader) = wire::echo_wire();
        let mut m = listing(&mut w, "yazi");
        m.store = Some(store);
        actions::act(&mut m, action, &mut w).unwrap();
        assert!(m.error.is_empty(), "{action}: {}", m.error);
        let saved = m.store.as_ref().unwrap().read();
        assert_eq!(
            saved.get("sort").unwrap().get("key").unwrap().as_str(),
            Some("size")
        );
        actions::act(&mut m, "sortName", &mut w).unwrap();
        let saved = m.store.as_ref().unwrap().read();
        assert_eq!(
            saved.get("sort").unwrap().get("key").unwrap().as_str(),
            Some("name")
        );
        assert!(m.error.is_empty());
        wire::finish(w, reader);
    }
}

#[test]
fn cycling_uses_size_and_date_descending_and_name_and_kind_ascending() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "yazi");
    m.sort = "name".into();
    for (key, reverse) in [
        ("size", true),
        ("date", true),
        ("kind", false),
        ("name", false),
    ] {
        actions::act(&mut m, "sortNext", &mut w).unwrap();
        assert_eq!((m.sort.as_str(), m.reverse), (key, reverse));
    }
    actions::act(&mut m, "sortSize", &mut w).unwrap();
    assert_eq!((m.sort.as_str(), m.reverse), ("size", false));
    actions::act(&mut m, "sortReverse", &mut w).unwrap();
    assert_eq!((m.sort.as_str(), m.reverse), ("size", true));
    actions::act(&mut m, "sortDate", &mut w).unwrap();
    assert_eq!((m.sort.as_str(), m.reverse), ("date", false));
    wire::finish(w, reader);
}

#[test]
fn shared_created_sort_setting_renders_created_heading_in_tui() {
    let settings = crate::uistate::from_file(r#"{"sort":{"key":"created","reverse":true}}"#);
    let m = crate::tui::model::Model::new(std::path::PathBuf::from("/tmp"), &settings);
    assert_eq!((m.sort.as_str(), m.reverse), ("created", true));
    assert_eq!(crate::tui::layout::sort_label(&m), "Created ▾");
}

// The GUI steps Created to Kind; the TUI takes the same step from the order the GUI saved.
#[test]
fn cycling_from_a_shared_created_order_reaches_kind() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "yazi");
    for from in ["date", "created", "btime"] {
        m.sort = from.into();
        m.reverse = true;
        actions::act(&mut m, "sortNext", &mut w).unwrap();
        assert_eq!((m.sort.as_str(), m.reverse), ("kind", false), "{from}");
    }
    wire::finish(w, reader);
}
