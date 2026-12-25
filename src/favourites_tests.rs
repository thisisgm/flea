use super::*;

fn parse(text: &str) -> Json {
    jsondoc::parse(text).expect("fixture JSON")
}

#[test]
fn simultaneous_appends_merge_under_the_existing_state_lock() {
    let sandbox = crate::backend::testdir::TestDir::new("favourites-concurrent");
    let store = uistore::Store::at(&sandbox.dir("state"), &sandbox.dir("config"));
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        // Four different places, because one place is one row: this proves four writes land.
        for name in ["a", "b", "c", "d"] {
            let store = &store;
            jobs.push(scope.spawn(move || {
                store.transform(|state| {
                    changed(
                        state,
                        &parse(&format!(
                            r#"{{"op":"add","record":{{"label":"{0}","path":"/{0}"}}}}"#,
                            name
                        )),
                    )
                })
            }));
        }
        for job in jobs {
            job.join().unwrap().unwrap();
        }
    });
    assert_eq!(
        store
            .read()
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        4
    );
    // The same place from four threads that start together, so the writes really do race.
    let gate = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        for _ in 0..4 {
            let store = &store;
            let gate = &gate;
            jobs.push(scope.spawn(move || {
                gate.wait();
                store.transform(|state| {
                    changed(
                        state,
                        &parse(r#"{"op":"add","record":{"label":"E","path":"/e"}}"#),
                    )
                })
            }));
        }
        for job in jobs {
            job.join().unwrap().unwrap();
        }
    });
    assert_eq!(
        store
            .read()
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        5,
        "four threads adding one place left more than the one row it is"
    );
}

// Issue 138: a place already held is kept once however it is spelled, and every other row stands.
#[test]
fn a_place_already_saved_is_kept_once_and_the_rest_of_the_file_stands() {
    // The tilde is the rail's own spelling of home, so the two forms are one place.
    let home = crate::userfile::home()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let state = uistate::from_file(
        r#"{"hidden":true,"places":{"favourites":[{"label":"A","path":"/a"},17,{"label":"","path":"bad"}]}}"#,
    );
    let held = state
        .get("places")
        .unwrap()
        .get("favourites")
        .unwrap()
        .as_array()
        .unwrap()
        .to_vec();
    for operation in [
        r#"{"op":"add","record":{"label":"A","path":"/a"}}"#,
        r#"{"op":"add","record":{"label":"Again","path":"/a/"}}"#,
        r#"{"op":"add","record":{"label":"Again","path":"/a///"}}"#,
    ] {
        let next = changed(&state, &parse(operation)).unwrap();
        let rows = next
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(
            rows,
            &held[..],
            "{} rewrote the list it should have left alone",
            operation
        );
        assert_eq!(next.get("hidden"), Some(&Json::Bool(true)));
    }
    let tilde = uistate::from_file(&format!(
        r#"{{"places":{{"favourites":[{{"label":"Work","path":"{}/Work"}}]}}}}"#,
        home
    ));
    let again = changed(
        &tilde,
        &parse(r#"{"op":"add","record":{"label":"Work","path":"~/Work"}}"#),
    )
    .unwrap();
    assert_eq!(
        again
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap(),
        tilde
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap(),
        "the tilde form of a place already held is the same place, and the stored row is its own"
    );
    let added = changed(
        &state,
        &parse(r#"{"op":"add","record":{"label":"B","path":"/b"}}"#),
    )
    .unwrap();
    assert_eq!(
        added
            .get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        4,
        "a place the list does not hold is still added"
    );
}

// Issue 138: the dedup reads a tilde against the home it has, and a box with no HOME has none.
#[test]
fn a_tilde_resolves_against_a_home_and_stays_as_written_without_one() {
    assert_eq!(resolved_under(Some("/home/gm"), "~/Work"), "/home/gm/Work");
    assert_eq!(resolved_under(Some("/home/gm"), "~"), "/home/gm");
    assert_eq!(resolved_under(None, "~/Work"), "~/Work");
    assert_eq!(resolved_under(None, "~"), "~");
    assert_eq!(resolved_under(Some("/home/gm"), "/a///"), "/a");
    assert_eq!(resolved_under(Some("/home/gm"), "/"), "/");
}

#[test]
fn stale_edit_is_refused_and_invalid_new_records_do_not_land() {
    let state = uistate::from_file(r#"{"places":{"favourites":[{"label":"A","path":"/a"}]}}"#);
    assert!(changed(&state, &parse(r#"{"op":"remove","index":0,"expected":[]}"#)).is_err());
    for operation in [
        r#"{"op":"add","record":{"label":" ","path":"/a"}}"#,
        r#"{"op":"add","record":{"label":"A","path":"relative"}}"#,
        r#"{"op":"add","record":{"label":"A","path":"javascript:alert(1)"}}"#,
    ] {
        assert!(changed(&state, &parse(operation)).is_err());
    }
}

// Favourites.qml shows the first line raw, so each refusal an add, move or rename can meet is a whole sentence with its capital and its period.
#[test]
fn a_refused_edit_is_a_whole_sentence_the_rail_can_show_raw() {
    let state =
        uistate::from_file(r#"{"places":{"favourites":[{"label":"A","path":"/a"},"damaged"]}}"#);
    let held = r#""expected":[{"label":"A","path":"/a"},"damaged"]"#;
    let refused = |operation: String| changed(&state, &parse(&operation)).map(|_| ()).unwrap_err();
    assert_eq!(
        refused(r#"{"op":"remove","index":0,"expected":[]}"#.to_string()),
        "Favorites changed in another window; try again."
    );
    assert_eq!(
        refused(r#"{"op":"add","record":{"label":" ","path":"/a"}}"#.to_string()),
        "A favorite name needs visible text."
    );
    assert_eq!(
        refused(format!(
            r#"{{"op":"rename","index":0,"label":" ",{}}}"#,
            held
        )),
        "A favorite name needs visible text."
    );
    assert_eq!(
        refused(format!(
            r#"{{"op":"rename","index":1,"label":"B",{}}}"#,
            held
        )),
        "This favorite is damaged and cannot be renamed. Remove it instead."
    );
    assert_eq!(
        refused(r#"{"op":"add","record":{"label":"B","path":"rel/x"}}"#.to_string()),
        "A favorite needs a full path, a path that starts with ~/, or a network address."
    );
    assert_eq!(
        refused(r#"{"op":"add","record":{"label":7,"path":"/a"}}"#.to_string()),
        "A favorite name must be text."
    );
    assert_eq!(
        refused(r#"{"op":"add","record":{"label":"B","path":7}}"#.to_string()),
        "A favorite path must be text."
    );
    assert_eq!(
        refused(format!(r#"{{"op":"rename","index":0,"label":7,{}}}"#, held)),
        "A favorite name must be text."
    );
}

#[test]
fn bounded_stdin_reads_past_max_arg_strlen_and_enforces_cap() {
    let favs: Vec<Json> = (0..2100)
        .map(|i| {
            Json::Obj(vec![
                ("label".into(), Json::Str(format!("folder-{i:04}"))),
                (
                    "path".into(),
                    Json::Str(format!("/home/user/Documents/folder-{i:04}")),
                ),
            ])
        })
        .collect();
    let op = Json::Obj(vec![
        ("op".into(), Json::Str("remove".into())),
        ("index".into(), Json::Num("0".into())),
        ("expected".into(), Json::Arr(favs.clone())),
    ]);
    let wire = jsondoc::render(&op);
    assert!(wire.len() > 131_072);
    let read = read_bounded(wire.as_bytes(), uistore::MAX_BYTES).unwrap();
    let parsed = jsondoc::parse(&read).unwrap();
    let state = uistate::patched(
        &Json::Null,
        &Json::Obj(vec![(
            "places".into(),
            Json::Obj(vec![("favourites".into(), Json::Arr(favs))]),
        )]),
    )
    .unwrap();
    let next = changed(&state, &parsed).unwrap();
    assert_eq!(
        next.get("places")
            .unwrap()
            .get("favourites")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2099
    );
    assert!(read_bounded(b"12345".as_slice(), 4).is_err());
    assert!(read_bounded(&[0xff, 0xfe][..], 16).is_err());
}
