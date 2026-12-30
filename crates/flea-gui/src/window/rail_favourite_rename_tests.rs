//! Favorite label changes through the live rail keys and writer.
use super::*;
use crate::window::settings::store::{Update, Worker};
use flea::ui_logic_rail_places::rail::{FavouriteError, RecordError};
use std::{
    fs,
    time::{Duration, Instant},
};

fn write_result(updates: &async_channel::Receiver<Update>) -> Update {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(update) = updates.try_recv()
            && !matches!(
                update,
                Update::Compositor(_) | Update::Notice(_) | Update::Loaded { through: 0, .. }
            )
        {
            return update;
        }
        assert!(
            Instant::now() < deadline,
            "the rename writer never answered"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn deliver(shell: &Entity<Shell>, update: Update, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.receive_settings(update, window, cx))
    });
    frame(cx);
}

fn rename_with_keys(shell: &Entity<Shell>, label: &str, cx: &mut VisualTestContext) {
    let index = favourite_row(shell, cx);
    focus_row(shell, index, cx);
    cx.simulate_keystrokes("f2");
    frame(cx);
    cx.simulate_input(label);
    cx.simulate_keystrokes("enter");
    frame(cx);
}

fn assert_notice(shell: &Entity<Shell>, key: &str, cx: &mut VisualTestContext) {
    let expected = shell.read_with(cx, |shell, _| shell.locale.catalog.tr(key));
    assert_eq!(ipc(shell, "statusPrimary", &[], cx).stdout.trim(), expected);
    assert_eq!(ipc(shell, "statusError", &[], cx).stdout.trim(), "true");
}

fn fixture_places(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    producer(shell, cx).update(cx, |producer, cx| {
        producer
            .places
            .update(cx, |places, _| places.exe = "/bin/false".into());
        producer.fixture_home("/fixture", "", cx);
    });
}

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
    let (shell, mut cx) = open(false, cx);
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
    rows(&shell, candidates, &mut cx);
    for index in 0..count {
        focus_row(&shell, index, &mut cx);
        cx.simulate_keystrokes("f2");
        frame(&mut cx);
        producer(&shell, &mut cx).read_with(&cx, |producer, _| {
            assert_eq!(producer.cursor(), Some(index));
            assert_eq!(producer.rename_index(), None, "rail row {index}");
        });
    }
}

#[gpui::test]
fn f2_renames_only_the_favorite_label_and_ignores_no_ops(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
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
    let path = scratch.path().join("ui.json");
    fs::write(&path, jsondoc::render(&initial)).unwrap();
    let script = scratch.path().join("flea");
    flea::executable_file::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = --favourites ] && [ \"$2\" = - ] || exit 1\ncat >> '{}'\ncp '{}' '{}' || exit 1\ncat '{}'\n",
            wire.display(),
            reply.display(),
            path.display(),
            reply.display()
        )
        .as_bytes(),
        0o700,
    )
    .unwrap();

    let producer = producer(&shell, &mut cx);
    fixture_places(&shell, &mut cx);
    let worker = Worker::at(path, script).unwrap();
    let updates = worker.updates.clone();
    shell.update(&mut cx, |shell, cx| {
        shell.set_settings_worker(worker);
        shell.rail_state(&initial, cx);
    });
    frame(&mut cx);
    let index = favourite_row(&shell, &mut cx);
    focus_row(&shell, index, &mut cx);

    for (draft, finish) in [
        (None, "enter"),
        (None, "backspace enter"),
        (Some("   "), "enter"),
        (Some("Draft"), "escape"),
    ] {
        cx.simulate_keystrokes("f2");
        frame(&mut cx);
        producer.read_with(&cx, |producer, _| {
            assert_eq!(producer.rename_index(), Some(index));
            assert_eq!(producer.rename_text(), " Docs ");
            assert!(producer.field_shown());
        });
        if let Some(draft) = draft {
            cx.simulate_input(draft);
            assert_eq!(
                producer.read_with(&cx, |producer, _| producer.rename_text()),
                draft
            );
        }
        cx.simulate_keystrokes(finish);
        frame(&mut cx);
        assert!(producer.read_with(&cx, |producer, _| producer.rename_index().is_none()));
        shell.read_with(&cx, |shell, _| {
            assert_eq!(shell.settings.revision, 0, "a no-op queues no write");
        });
    }

    rename_with_keys(&shell, "  Archive  ", &mut cx);
    deliver(&shell, write_result(&updates), &mut cx);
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
    producer.read_with(&cx, |producer, _| {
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
    let (shell, mut cx) = open(false, cx);
    let producer = producer(&shell, &mut cx);
    fixture_places(&shell, &mut cx);
    let (writes, queue) = std::sync::mpsc::channel();
    let (_send, updates) = async_channel::unbounded();
    shell.update(&mut cx, |shell, _| {
        shell.set_settings_worker(Worker { writes, updates })
    });
    let original =
        jsondoc::parse(r#"{"places":{"favourites":[{"label":"Docs","path":"/docs"}]}}"#).unwrap();

    for changed in [
        r#"{"places":{"favourites":[]}}"#,
        r#"{"places":{"favourites":[{"label":"Other","path":"/docs"}]}}"#,
    ] {
        shell.update(&mut cx, |shell, cx| shell.rail_state(&original, cx));
        frame(&mut cx);
        let index = favourite_row(&shell, &mut cx);
        focus_row(&shell, index, &mut cx);
        cx.simulate_keystrokes("f2");
        frame(&mut cx);
        cx.simulate_input("Draft");
        shell.update(&mut cx, |shell, cx| {
            producer.update(cx, |producer, cx| producer.commit_rename(cx));
            shell.rail_state(&jsondoc::parse(changed).unwrap(), cx);
        });
        frame(&mut cx);
        assert_eq!(
            ipc(&shell, "railRenameEditorLive", &[], &mut cx)
                .stdout
                .trim(),
            "false"
        );
        assert!(!ipc(&shell, "railLabels", &[], &mut cx)
            .stdout
            .contains("Draft"));
        assert!(queue.try_recv().is_err(), "a stale rename queues no write");
        assert_notice(&shell, "menu.refusal.unavailable", &mut cx);
    }
}

#[gpui::test]
fn u08_failed_favorite_write_keeps_the_old_rows_and_reports_the_failure(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    fixture_places(&shell, &mut cx);
    let scratch = crate::dirwake::tests::scratch("favorite-rename-failed");
    let path = scratch.path().join("ui.json");
    let original = r#"{"places":{"favourites":[{"label":"Docs","path":"/docs"}]}}"#;
    fs::write(&path, original).unwrap();
    let worker = Worker::at(path, "/bin/false".into()).unwrap();
    let updates = worker.updates.clone();
    shell.update(&mut cx, |shell, cx| {
        shell.set_settings_worker(worker);
        shell.rail_state(&jsondoc::parse(original).unwrap(), cx);
    });
    frame(&mut cx);

    rename_with_keys(&shell, "Lost", &mut cx);
    let failed = write_result(&updates);
    assert!(matches!(failed, Update::FavouriteFailed { .. }));

    // Hold the first acknowledgment so the second edit reaches the busy writer.
    rename_with_keys(&shell, "Busy", &mut cx);
    assert_notice(&shell, "places.favorite.busy", &mut cx);
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.settings.favourite_writes, [1]);
        assert_eq!(shell.settings.revision, 1, "the busy edit queues no write");
    });

    shell.update(&mut cx, |shell, cx| {
        shell.status_messages(cx, |messages, now| messages.dismiss(now))
    });
    frame(&mut cx);
    deliver(&shell, failed, &mut cx);
    assert_notice(&shell, "settings.error.not_saved", &mut cx);
    let labels = ipc(&shell, "railLabels", &[], &mut cx).stdout;
    assert!(labels.contains("Docs"));
    assert!(!labels.contains("Lost") && !labels.contains("Busy"));
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.favourite_writes.is_empty())
    });
}

#[gpui::test]
fn late_favorite_rename_reply_does_not_restore_a_removed_favorite(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(false, cx);
    fixture_places(&shell, &mut cx);
    let scratch = crate::dirwake::tests::scratch("favorite-rename-overlap");
    let path = scratch.path().join("ui.json");
    let script = scratch.path().join("flea");
    let initial = r#"{"places":{"favourites":[{"label":"A","path":"/docs"}]}}"#;
    let committed = r#"{"places":{"favourites":[{"label":"B","path":"/docs"}]}}"#;
    let removed = r#"{"places":{"favourites":[]}}"#;
    fs::write(&path, initial).unwrap();
    flea::executable_file::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = --favourites ] || exit 1\nprintf '%s\\n' '{}' > '{}' || exit 1\nprintf '%s\\n' '{}' > '{}' || exit 1\nprintf '%s\\n' '{}'\n",
            committed,
            path.display(),
            removed,
            path.display(),
            committed
        )
        .as_bytes(),
        0o700,
    )
    .unwrap();
    let worker = Worker::at(path.clone(), script).unwrap();
    let updates = worker.updates.clone();
    shell.update(&mut cx, |shell, cx| {
        shell.set_settings_worker(worker);
        shell.rail_state(&jsondoc::parse(initial).unwrap(), cx);
    });
    frame(&mut cx);

    rename_with_keys(&shell, "B", &mut cx);
    let reply = write_result(&updates);
    assert!(matches!(reply, Update::Loaded { saved: false, .. }));
    let body = fs::read_to_string(path).unwrap();
    assert_eq!(body.trim(), removed);
    // The other window's removal is delivered before the queued rename acknowledgment.
    deliver(
        &shell,
        Update::Loaded {
            document: flea::uistate::from_file(&body),
            through: 0,
            saved: false,
        },
        &mut cx,
    );
    shell.read_with(&cx, |shell, _| {
        assert_eq!(shell.settings.favourite_writes, [1]);
    });
    deliver(&shell, reply, &mut cx);
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.favourite_writes.is_empty());
        assert!(
            flea::ui_logic_rail_places::order::saved_places(&shell.launch.settings.data)
                .favourites
                .is_empty()
        );
    });
    producer(&shell, &mut cx).read_with(&cx, |producer, cx| {
        assert!(producer.places.read(cx).favourites.records.is_empty());
        assert!(producer
            .entries()
            .iter()
            .all(|entry| entry.group != Group::Favourite));
    });
}
