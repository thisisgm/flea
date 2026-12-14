//! Mounted scan errors and their matching footer entries.
use super::*;

#[gpui::test]
fn failed_scan_names_the_destination_and_keeps_the_last_good_path(cx: &mut TestAppContext) {
    let (backend, _receiver) = Backend::test_channel();
    let handle = open(cx, backend);
    frame(cx, handle);
    for name in ["missing", "elsewhere"] {
        let target = format!("/files/Studio/{name}");
        refuse(cx, handle, &target, "item not found", 0);
        frame(cx, handle);
        let drawn = facts(cx, handle).unwrap();
        assert_eq!(
            drawn.sentence.as_ref(),
            format!("{target} could not be read.")
        );
        assert_eq!(drawn.detail.as_ref(), "Go to folder · Ctrl+L");
        assert!(marks(cx, handle, "fb1-state-detail").is_some());
        handle
            .update(cx, |shell, _, _| {
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.path, "/files");
                assert_eq!(host.pane.path(), "/files");
                assert_eq!(host.pane.state.target, target);
            })
            .unwrap();
    }
}

#[gpui::test]
fn failed_scan_uses_the_display_root_and_keeps_controls_out_of_the_caption(
    cx: &mut TestAppContext,
) {
    let (backend, _receiver) = Backend::test_channel();
    let handle = open(cx, backend);
    frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            shell.chrome.aliases =
                crate::path::crumbs::remember_alias(&[], "/mount/id", "Archive", None);
        })
        .unwrap();
    refuse(cx, handle, "/mount/id/a\u{202e}b\nc", "item not found", 0);
    frame(cx, handle);
    assert_eq!(
        facts(cx, handle).unwrap().sentence.as_ref(),
        "Archive/abc could not be read."
    );
}

#[gpui::test]
fn only_the_mounted_scans_own_footer_entry_is_hidden(cx: &mut TestAppContext) {
    let (backend, _receiver) = Backend::test_channel();
    let handle = open(cx, backend);
    frame(cx, handle);
    refuse(cx, handle, "/files/missing", "item not found", 0);
    frame(cx, handle);
    let line = handle
        .update(cx, |shell, _, cx| shell.footer(cx).read(cx).line.clone())
        .unwrap();
    let text = line.read_with(cx, |line, _| {
        assert!(line.drawn().primary.is_empty());
        let queued = line.messages().shown();
        assert!(queued.is_error);
        queued.text
    });
    assert!(!text.is_empty());
    assert!(facts(cx, handle).unwrap().sentence.contains("missing"));
    handle
        .update(cx, |shell, _, cx| {
            shell.status_messages(cx, |messages, now| {
                messages.say_tracked_error(&text, now);
            });
            assert!(shell.status_escape(cx));
        })
        .unwrap();
    frame(cx, handle);
    line.read_with(cx, |line, _| {
        assert_eq!(line.drawn().primary.as_ref(), text)
    });
    handle
        .update(cx, |shell, _, cx| {
            assert!(shell.status_escape(cx));
            shell.status_note("Unrelated notice", cx);
        })
        .unwrap();
    frame(cx, handle);
    line.read_with(cx, |line, _| {
        assert_eq!(line.drawn().primary.as_ref(), "Unrelated notice")
    });

    refuse(cx, handle, "/files/other", "item not found", 0);
    frame(cx, handle);
    line.read_with(cx, |line, _| assert!(line.drawn().primary.is_empty()));
    set_kind(cx, handle, Kind::Empty);
    frame(cx, handle);
    line.read_with(cx, |line, _| {
        assert!(line.drawn().error);
        assert!(line.drawn().primary.contains("other"));
    });
}
