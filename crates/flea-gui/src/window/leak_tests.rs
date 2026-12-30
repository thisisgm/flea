use super::{
    dispatch::test_shell::{land, open_root, open_root_with},
    selection_preview::{docs::Doc, Mounted},
    startup::View,
};
use crate::{backend::Event, g2::quick_look_overlay::doc, state::Shell};
use flea::protocol::RowFacts;
use gpui::{App, Entity, LeakDetectorSnapshot, TestAppContext, VisualTestContext, WeakEntity};
use std::time::Duration;

fn snapshot_for_window(cx: &TestAppContext) -> LeakDetectorSnapshot {
    // The shared plugin service belongs to the app across window closes.
    cx.update(|app| drop(crate::g2::plugins::service(app)));
    cx.read(App::leak_detector_snapshot)
}

fn files() -> Vec<RowFacts> {
    ["first.txt", "second.txt"]
        .map(|name| RowFacts {
            name: name.into(),
            kind: "Plain text".into(),
            icon: "text-plain".into(),
            mode: 0o100644,
            size: 100,
            ..Default::default()
        })
        .into()
}

fn settle(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..3 {
        cx.advance_clock(Duration::from_millis(300));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
        });
        cx.run_until_parked();
    }
}

fn close(shell: Entity<Shell>, cx: &mut VisualTestContext) {
    let weak = shell.downgrade();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(!shell.close(window, cx), "wait for the pane backend");
            shell.receive(0, Event::Drained, window, cx);
        });
    });
    drop(shell);
    cx.run_until_parked();
    // The final external handle was dropped outside a GPUI effect cycle.
    cx.cx.update(|_| {});
    assert!(cx.cx.read(|app| app.windows().is_empty()));
    weak.assert_released();
}

#[gpui::test]
fn shell_releases_after_tab_and_window_close(cx: &mut TestAppContext) {
    let snapshot = snapshot_for_window(cx);
    let (shell, mut window) = open_root(cx, "default");
    land(&shell, &mut window, "/files", files(), 1);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_tab(0, "/files/child".into(), window, cx);
            assert_eq!(shell.strip.tabs[0].count(), 2);
        });
    });
    land(&shell, &mut window, "/files/child", files(), 2);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell.tab_action("tabClose", window, cx));
            assert_eq!(shell.strip.tabs[0].count(), 1);
        });
    });
    close(shell, &mut window);
    cx.read(|app| app.assert_no_new_leaks(&snapshot));
}

#[gpui::test]
fn quick_look_releases_its_document_after_dismissal(cx: &mut TestAppContext) {
    let snapshot = snapshot_for_window(cx);
    let (shell, mut window) = open_root(cx, "default");
    land(&shell, &mut window, "/files", files(), 1);
    window.simulate_keystrokes("space");
    settle(&mut window);
    let document = shell.read_with(&window, |shell, app| {
        let look = shell.quick_look.as_ref().unwrap().view.read(app);
        let doc::View::Code(view) = &look.subject().unwrap().body.doc().unwrap().view else {
            panic!("Quick Look must mount a text document");
        };
        view.downgrade()
    });
    window.simulate_keystrokes("escape");
    settle(&mut window);
    assert!(!shell.read_with(&window, Shell::quick_look_open));
    window.cx.update(|_| {});
    document.assert_released();
    close(shell, &mut window);
    cx.read(|app| app.assert_no_new_leaks(&snapshot));
}

fn column_document(
    shell: &Entity<Shell>,
    cx: &VisualTestContext,
    name: &str,
) -> WeakEntity<crate::g2::doc_preview::code::CodeView> {
    shell.read_with(cx, |shell, app| {
        let preview = shell.selection_preview(0).expect("selection preview");
        let preview = preview.read(app);
        let frame = preview
            .pending
            .as_ref()
            .or(preview.drawn.as_ref())
            .expect("a document frame");
        assert_eq!(frame.subject.row.name, name);
        let Mounted::Doc(Doc::Code(view)) = &frame.mounted else {
            panic!("the selection preview must mount a text document");
        };
        view.downgrade()
    })
}

#[gpui::test]
fn selection_preview_releases_documents_after_switch_and_clear(cx: &mut TestAppContext) {
    let snapshot = snapshot_for_window(cx);
    let (shell, mut window) = open_root_with(
        cx,
        r#""keys":"default","view":"columns","preview":{"column":true}"#,
        None,
    );
    land(&shell, &mut window, "/files", files(), 1);
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                crate::backend::Backend::test_reply_line(
                    r#"{"t":"fsinfo","path":"/files","fs":"tmpfs","dev":1,"total":100,"free":90,"class":"local"}"#,
                ),
                window,
                cx,
            );
        });
    });
    settle(&mut window);
    let first = column_document(&shell, &window, "first.txt");
    window.simulate_keystrokes("down");
    settle(&mut window);
    let second = column_document(&shell, &window, "second.txt");
    window.cx.update(|_| {});
    first.assert_released();
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_view(View::List, window, cx));
    });
    settle(&mut window);
    window.cx.update(|_| {});
    second.assert_released();
    close(shell, &mut window);
    cx.read(|app| app.assert_no_new_leaks(&snapshot));
}

#[gpui::test]
fn shell_releases_settings_properties_bulk_rename_and_modal(cx: &mut TestAppContext) {
    let snapshot = snapshot_for_window(cx);
    let (shell, mut window) = open_root(cx, "windows");
    land(&shell, &mut window, "/files", files(), 1);

    window.simulate_keystrokes("ctrl-,");
    settle(&mut window);
    let settings_panel = shell.read_with(&window, |shell, _| {
        assert!(shell.settings.opened);
        shell
            .settings
            .panel
            .as_ref()
            .expect("Settings panel")
            .downgrade()
    });
    window.simulate_keystrokes("escape");
    settle(&mut window);
    assert!(!shell.read_with(&window, |shell, _| shell.settings.opened));

    // Properties and Bulk Rename own no GPUI entities.
    window.simulate_keystrokes("alt-enter");
    settle(&mut window);
    assert!(shell.read_with(&window, |shell, _| shell.properties.is_some()));
    window.simulate_keystrokes("escape");
    settle(&mut window);
    assert!(shell.read_with(&window, |shell, _| shell.properties.is_none()));

    shell.update(&mut window, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = vec![0, 1];
        host.input.selection.changed(&host.selected);
    });
    window.simulate_keystrokes("f2");
    window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                Event::Paths(vec!["/files/first.txt".into(), "/files/second.txt".into()]),
                window,
                cx,
            );
        });
    });
    settle(&mut window);
    assert!(shell.read_with(&window, |shell, _| shell.rename.bulk.is_some()));
    window.simulate_keystrokes("escape");
    settle(&mut window);
    assert!(shell.read_with(&window, |shell, _| shell.rename.bulk.is_none()));

    let modal = window.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.open_overlay_copy_to(false, "/files", window, cx);
            shell.overlay.as_ref().expect("copy modal").downgrade()
        })
    });
    window.simulate_keystrokes("escape");
    settle(&mut window);
    assert!(shell.read_with(&window, |shell, app| {
        !shell.overlay.as_ref().unwrap().read(app).model.open()
    }));
    close(shell, &mut window);
    settings_panel.assert_released();
    modal.assert_released();
    cx.read(|app| app.assert_no_new_leaks(&snapshot));
}
