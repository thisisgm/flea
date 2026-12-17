//! Favorite label changes through the live rail keys and writer.
use super::*;
use flea::ui_logic_rail_places::rail::{FavouriteError, RecordError};
use std::fs;

fn focus_row(shell: &Entity<Shell>, index: usize, cx: &mut VisualTestContext) {
    let producer = producer(shell, cx);
    shell.update(cx, |shell, cx| shell.rail_focus(true, cx));
    producer.update(cx, |producer, cx| producer.set_cursor(index, cx));
    frame(cx);
}

fn favourite_row(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    producer(shell, cx).read_with(cx, |producer, _| {
        producer
            .entries()
            .iter()
            .position(|entry| entry.group == Group::Favourite)
            .expect("a saved favorite is on the rail")
    })
}

#[gpui::test]
fn f2_ignores_rail_rows_without_an_editable_saved_favorite(cx: &mut TestAppContext) {
    let (shell, cx) = open(false, cx);
    let mut candidates = Vec::new();
    for (group, kind) in [
        (Group::Home, Kind::Home),
        (Group::Favorite, Kind::Favorite),
        (Group::Device, Kind::Volume),
        (Group::Trash, Kind::Trash),
        (Group::Favourite, Kind::Favourite),
    ] {
        candidates.push(RailEntry {
            group,
            kind,
            ..row("Place", "/place")
        });
    }
    for error in [
        FavouriteError::Record(RecordError::InvalidPath),
        FavouriteError::Status("Unavailable".into()),
    ] {
        candidates.push(RailEntry {
            group: Group::Favourite,
            kind: Kind::Favourite,
            favourite_index: Some(0),
            error: Some(error),
            ..row("Broken", "/broken")
        });
    }
    let count = candidates.len();
    rows(&shell, candidates, cx);
    for index in 0..count {
        focus_row(&shell, index, cx);
        cx.simulate_keystrokes("f2");
        frame(cx);
        producer(&shell, cx).read_with(cx, |producer, _| {
            assert_eq!(producer.cursor(), Some(index));
            assert_eq!(producer.rename_index(), None, "rail row {index}");
        });
    }
}

#[gpui::test]
fn f2_renames_only_the_favorite_label_and_ignores_no_ops(cx: &mut TestAppContext) {
    let (shell, cx) = open(false, cx);
    let scratch = crate::dirwake::tests::scratch("favorite-rename");
    let folder = scratch.path().join("docs");
    fs::create_dir(&folder).unwrap();
    let canary = folder.join("keep");
    fs::write(&canary, b"keep the folder").unwrap();
    let state = |label| {
        let patch = jsondoc::parse(&format!(
            r#"{{"places":{{"favourites":[{{"label":"{label}","path":"{}"}}]}}}}"#,
            folder.display()
        ))
        .unwrap();
        flea::uistate::patched(&Json::Null, &patch).unwrap()
    };
    let initial = state(" Docs ");
    let renamed = state("Archive");
    let reply = scratch.path().join("reply");
    fs::write(&reply, jsondoc::render(&renamed)).unwrap();
    let wire = scratch.path().join("wire");
    let script = scratch.path().join("flea");
    flea::executable_file::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = --favourites ] || exit 1\ncase \"$2\" in *'\"op\":\"rename\"'*) ;; *) exit 1 ;; esac\nprintf '%s\\n' \"$2\" >> '{}'\ncat '{}'\n",
            wire.display(),
            reply.display()
        )
        .as_bytes(),
        0o700,
    )
    .unwrap();

    let producer = producer(&shell, cx);
    producer.update(cx, |producer, cx| {
        producer.places.update(cx, |places, _| places.exe = script);
        producer.fixture_home("/fixture", "", cx);
    });
    shell.update(cx, |shell, cx| shell.rail_state(&initial, cx));
    frame(cx);
    let index = favourite_row(&shell, cx);
    focus_row(&shell, index, cx);

    for (draft, finish) in [
        (None, "enter"),
        (None, "backspace enter"),
        (Some("   "), "enter"),
        (Some("Draft"), "escape"),
    ] {
        cx.simulate_keystrokes("f2");
        frame(cx);
        producer.read_with(cx, |producer, _| {
            assert_eq!(producer.rename_index(), Some(index));
            assert_eq!(producer.rename_text(), " Docs ");
            assert!(producer.field_shown());
        });
        if let Some(draft) = draft {
            cx.simulate_input(draft);
            assert_eq!(
                producer.read_with(cx, |producer, _| producer.rename_text()),
                draft
            );
        }
        cx.simulate_keystrokes(finish);
        frame(cx);
        assert!(producer.read_with(cx, |producer, _| producer.rename_index().is_none()));
        assert!(
            !wire.exists(),
            "an unchanged, blank or cancelled edit writes nothing"
        );
    }

    cx.simulate_keystrokes("f2");
    frame(cx);
    cx.simulate_input("  Archive  ");
    cx.simulate_keystrokes("enter");
    frame(cx);
    let operation = jsondoc::parse(&fs::read_to_string(&wire).unwrap()).unwrap();
    assert_eq!(operation.get("op").and_then(Json::as_str), Some("rename"));
    assert_eq!(operation.get("index").and_then(Json::as_f64), Some(0.));
    assert_eq!(
        operation.get("label").and_then(Json::as_str),
        Some("Archive")
    );
    assert_eq!(
        flea::favourites::changed(&initial, &operation).unwrap(),
        renamed
    );
    producer.read_with(cx, |producer, _| {
        let favorite = producer
            .entries()
            .into_iter()
            .find(|entry| entry.group == Group::Favourite)
            .unwrap();
        assert_eq!(favorite.label, "Archive");
        assert_eq!(favorite.path, folder.to_str().unwrap());
    });
    assert_eq!(fs::read(&canary).unwrap().as_slice(), b"keep the folder");
}

#[gpui::test]
fn favorite_rename_refuses_an_index_or_record_changed_before_delivery(cx: &mut TestAppContext) {
    let (shell, cx) = open(false, cx);
    let producer = producer(&shell, cx);
    producer.update(cx, |producer, cx| {
        producer
            .places
            .update(cx, |places, _| places.exe = "/bin/false".into());
        producer.fixture_home("/fixture", "", cx);
    });
    let original =
        jsondoc::parse(r#"{"places":{"favourites":[{"label":"Docs","path":"/docs"}]}}"#).unwrap();

    for changed in [
        r#"{"places":{"favourites":[]}}"#,
        r#"{"places":{"favourites":[{"label":"Other","path":"/docs"}]}}"#,
    ] {
        shell.update(cx, |shell, cx| shell.rail_state(&original, cx));
        frame(cx);
        let index = favourite_row(&shell, cx);
        focus_row(&shell, index, cx);
        cx.simulate_keystrokes("f2");
        frame(cx);
        cx.simulate_input("Draft");
        shell.update(cx, |shell, cx| {
            producer.update(cx, |producer, cx| producer.commit_rename(cx));
            shell.rail_state(&jsondoc::parse(changed).unwrap(), cx);
        });
        frame(cx);
        assert_eq!(
            ipc(&shell, "railRenameEditorLive", &[], cx).stdout.trim(),
            "false"
        );
        assert!(!ipc(&shell, "railLabels", &[], cx).stdout.contains("Draft"));
        producer.read_with(cx, |producer, cx| {
            let writer = producer.places.read(cx);
            assert!(!writer.favourites.busy);
            assert!(
                writer.said.is_none(),
                "a stale rename never reaches the writer"
            );
        });
    }
}
