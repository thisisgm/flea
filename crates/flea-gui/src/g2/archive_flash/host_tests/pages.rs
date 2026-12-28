//! Flash and Trash share a pane one at a time: the page that is drawn owns the keys, and a write outlives the page and its tab.
use super::*;

const IMAGE: &str = r#"{"t":"flashimage","path":"/files/disk.img","kind":"img","bytes":100,"unpacked":100,"known":true,"member":""}"#;
const DRIVE: &str = r#"{"t":"flashtargets","drives":[{"dev":"sdz","seq":3,"serial":"S1","label":"STICK","model":"Fixture","bytes":4096,"volumes":[],"refused":""}]}"#;
const STARTED: &str = r#"{"t":"flashstarted","id":31,"total":100,"known":true}"#;

/// One pane with Flash on its Flash button, ready to write.
fn ready(cx: &mut TestAppContext) -> (Handle, impl FnMut() -> Option<String> + use<>) {
    let (handle, mut requests, _) = start(cx);
    edit(cx, handle, |shell, _, cx| {
        shell.view = View::List;
        shell.launch.settings.rail_width = 192.;
        shell.mount_rail(cx);
    });
    frame(cx, handle);
    choose(cx, handle, 44, "flashDrive", "", &["/files/disk.img"]);
    receive(cx, handle, 0, IMAGE);
    receive(cx, handle, 0, DRIVE);
    for _ in 0..4 {
        let seat = edit(cx, handle, |shell, _, _| {
            shell.operations.archive.flash.park()
        });
        if seat == crate::g2::archive_flash::flash::Seat::Flash {
            break;
        }
        keys(cx, handle, "down");
    }
    drain(&mut requests);
    (handle, requests)
}

fn trash_line(cx: &mut TestAppContext, handle: Handle, op: &str, fields: &str) {
    edit(cx, handle, |shell, window, cx| {
        let host = shell.trash.as_ref().unwrap();
        let id = host.pane.read(cx).view().request_id;
        let line = format!(r#"{{"t":"trashbrowse","id":{id},"op":"{op}","ok":true{fields}}}"#);
        shell.receive(host.side, BackendEvent::TrashLine(line), window, cx);
    });
    frame(cx, handle);
    cx.run_until_parked();
    frame(cx, handle);
}

fn open_trash(cx: &mut TestAppContext, handle: Handle) {
    edit(cx, handle, |shell, window, cx| {
        shell.mount_trash(window, cx);
        let pane = shell.trash.as_ref().unwrap().pane.clone();
        pane.update(cx, |pane, _| pane.monitor_start = None);
        shell.focus_pane(0, cx);
        assert!(shell.trash_action("openTrash", window, cx));
    });
    frame(cx, handle);
}

fn answer_trash(cx: &mut TestAppContext, handle: Handle) {
    trash_line(
        cx,
        handle,
        "list",
        r#", "total":2,"start":0,"present":["trash:///a","trash:///b"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6},{"uri":"trash:///b","original":"/files/b.txt","identity":"b","size":6}]"#,
    );
    trash_line(cx, handle, "summary", r#", "bytes":12,"partial":false"#);
}

/// What the frame drew: Trash, Flash.
fn drawn(cx: &mut TestAppContext, handle: Handle) -> (bool, bool) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    ["trash-view", "op2-flash"]
        .map(|page| visual.debug_bounds(page).is_some())
        .into()
}

fn writes(lines: &[String]) -> Vec<&String> {
    lines
        .iter()
        .filter(|line| line.contains(r#""c":"flash""#) || line.contains(r#""c":"flashcancel""#))
        .collect()
}

#[test]
fn trash_over_flash_takes_the_pane_and_every_key() {
    for running in [false, true] {
        for key in ["down", "enter", "space", "escape"] {
            let mut cx = crate::list::bench::real_cx();
            let (handle, mut requests) = ready(&mut cx);
            if running {
                keys(&mut cx, handle, "enter");
                receive(&mut cx, handle, 0, STARTED);
            }
            open_trash(&mut cx, handle);
            drain(&mut requests);
            // The first read has not landed yet, and Flash already has no hold on the keys.
            keys(&mut cx, handle, "enter");
            let sent = drain(&mut requests);
            assert!(writes(&sent).is_empty(), "running {running}: {sent:?}");
            assert_eq!(
                drawn(&mut cx, handle),
                (false, true),
                "running {running}: Flash stays drawn until Trash is"
            );
            answer_trash(&mut cx, handle);
            assert_eq!(
                drawn(&mut cx, handle),
                (true, false),
                "running {running}: Trash alone is drawn"
            );
            let before = edit(&mut cx, handle, |shell, _, cx| {
                shell.trash.as_ref().unwrap().pane.read(cx).view().cursor
            });
            keys(&mut cx, handle, key);
            let sent = drain(&mut requests);
            assert!(
                writes(&sent).is_empty(),
                "running {running}: {key} reached Flash: {sent:?}"
            );
            let (cursor, opened) = edit(&mut cx, handle, |shell, _, cx| {
                let view = shell.trash.as_ref().unwrap().pane.read(cx).view();
                (view.cursor, view.opened)
            });
            match key {
                "down" => assert_eq!(cursor, before + 1, "running {running}"),
                "escape" => assert!(!opened, "running {running}: Escape leaves Trash"),
                _ => assert!(opened, "running {running}: {key}"),
            }
        }
    }
}

#[test]
fn flash_from_the_sidebar_replaces_an_open_trash() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = start(&mut cx);
    edit(&mut cx, handle, |shell, _, cx| {
        shell.view = View::List;
        shell.mount_rail(cx);
    });
    frame(&mut cx, handle);
    open_trash(&mut cx, handle);
    answer_trash(&mut cx, handle);
    assert_eq!(drawn(&mut cx, handle), (true, false));
    drain(&mut requests);
    choose(&mut cx, handle, 44, "flashDrive", "", &["/files/disk.img"]);
    receive(&mut cx, handle, 0, IMAGE);
    receive(&mut cx, handle, 0, DRIVE);
    assert_eq!(
        drawn(&mut cx, handle),
        (false, true),
        "Flash alone is drawn"
    );
    let opened = edit(&mut cx, handle, |shell, _, cx| {
        let trash = shell.trash.as_ref();
        trash.is_some_and(|host| host.pane.read(cx).view().opened)
    });
    assert!(!opened, "Trash closed first");
    let park = |cx: &mut TestAppContext| {
        edit(cx, handle, |shell, _, _| {
            shell.operations.archive.flash.park()
        })
    };
    let before = park(&mut cx);
    keys(&mut cx, handle, "down");
    assert_ne!(park(&mut cx), before, "Flash has the keys");
}

/// Trash still waits for its first read over Flash: Escape gives Flash its keys back, and a new image keeps the pane.
#[test]
fn a_flash_takes_its_pane_back_from_a_waiting_trash() {
    for escape in [true, false] {
        let mut cx = crate::list::bench::real_cx();
        let (handle, mut requests) = ready(&mut cx);
        open_trash(&mut cx, handle);
        if escape {
            keys(&mut cx, handle, "escape");
        } else {
            choose(&mut cx, handle, 46, "flashDrive", "", &["/files/disk.img"]);
        }
        let wait = std::time::Duration::from_millis(crate::feedback::delay::SHOW_AFTER_MS);
        cx.executor().advance_clock(wait);
        cx.run_until_parked();
        frame(&mut cx, handle);
        assert_eq!(drawn(&mut cx, handle), (false, true), "escape {escape}");
        let keyed = edit(&mut cx, handle, |shell, window, cx| {
            shell.flash_has_keys(window, cx)
        });
        assert!(keyed, "escape {escape}: Flash has the keys");
        assert!(writes(&drain(&mut requests)).is_empty(), "escape {escape}");
    }
}

/// The write is asked for but not confirmed: a tab change keeps its page, and the confirmation lands on it.
#[test]
fn a_tab_change_keeps_a_flash_that_is_about_to_write() {
    for action in ["tabNew", "tabNext"] {
        let mut cx = crate::list::bench::real_cx();
        let (handle, mut requests) = ready(&mut cx);
        if action == "tabNext" {
            edit(&mut cx, handle, |shell, window, cx| {
                shell.tab_action("tabNew", window, cx)
            });
            frame(&mut cx, handle);
            choose(&mut cx, handle, 45, "flashDrive", "", &["/files/disk.img"]);
            receive(&mut cx, handle, 0, IMAGE);
            receive(&mut cx, handle, 0, DRIVE);
            keys(&mut cx, handle, "down down down");
            drain(&mut requests);
        }
        keys(&mut cx, handle, "enter");
        let sent = drain(&mut requests);
        assert_eq!(writes(&sent).len(), 1, "{action}: {sent:?}");
        edit(&mut cx, handle, |shell, window, cx| {
            assert!(shell.tab_action(action, window, cx))
        });
        frame(&mut cx, handle);
        assert!(drawn(&mut cx, handle).1, "{action}: the page stays");
        receive(&mut cx, handle, 0, STARTED);
        assert!(drawn(&mut cx, handle).1, "{action}: the write is shown");
        let running = edit(&mut cx, handle, |shell, _, _| {
            shell.operations.archive.flash.running()
        });
        assert!(running, "{action}");
        let sent = drain(&mut requests);
        assert!(writes(&sent).is_empty(), "{action}: asked once: {sent:?}");
    }
}
