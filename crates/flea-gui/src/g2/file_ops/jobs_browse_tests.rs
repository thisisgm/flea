use super::*;
use crate::g2::drag_drop::router::{self, Native};
use flea::ui_logic_drag_drop::URILIST;
use gpui::{ExternalPaths, FileDropEvent, MouseDownEvent, NativeDragAction};
use std::{rc::Rc, sync::Arc};

#[test]
fn jobs_browse_list_press_selects_the_row_beside_the_card() {
    select_beside_card(View::List);
}

#[test]
fn jobs_browse_columns_press_selects_the_row_beside_the_card() {
    select_beside_card(View::Columns);
}

fn select_beside_card(view: View) {
    let (mut cx, handle, _received) = open(view);
    start(&mut cx, handle);
    reset(&mut cx, handle);
    let jobs = bounds(&mut cx, handle, "op1-jobs");
    let beside = point(jobs.left() + px(5.), jobs.top() - px(20.));
    assert!(track(&mut cx, handle, view).contains(&beside) && !jobs.contains(&beside));
    let row = if view == View::Columns {
        column_row(&mut cx, handle, beside)
    } else {
        list_row(&mut cx, handle, beside)
    };
    assert_ne!(row, 0);
    press(&mut cx, handle, beside, MouseButton::Left);
    update(&mut cx, handle, |shell, _, cx| {
        assert!(shell.jobs_card_showing(cx));
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            (host.pane.cursor, host.selected.as_slice()),
            (row, &[row][..]),
            "{view:?}: a press beside the Jobs card selects the row"
        );
    });
}

#[test]
fn jobs_browse_middle_click_respects_the_card_frame() {
    let (mut cx, handle, _received, covered, beside) = list_of_folders();
    let before = update(&mut cx, handle, |shell, _, _| shell.strip.tabs[0].count());
    update(&mut cx, handle, |shell, window, cx| {
        assert!(shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .drawn
            .mask
            .contains(&covered));
        shell.middle_tab_pointer(
            &MouseDownEvent {
                position: covered,
                button: MouseButton::Middle,
                ..Default::default()
            },
            window,
            cx,
        );
        assert_eq!(shell.strip.tabs[0].count(), before);
    });
    press(&mut cx, handle, beside, MouseButton::Middle);
    update(&mut cx, handle, |shell, _, _| {
        assert_eq!(shell.strip.tabs[0].count(), before + 1);
    });
}

#[test]
fn jobs_browse_drag_cue_and_spring_respect_the_card_frame() {
    let (mut cx, handle, _received, covered, beside) = list_of_folders();
    let row = list_row(&mut cx, handle, beside);
    let dest = folder_at(&mut cx, handle, beside);
    update(&mut cx, handle, |shell, _, _| {
        shell.launch.settings.data = flea::jsondoc::parse(
            r#"{"openFoldersWhileDragging":true,"preview":{"thumbnails":"off"}}"#,
        )
        .unwrap();
    });
    native_offer(&mut cx, handle, covered, false);
    let mut visual = VisualTestContext::from_window(handle.into(), &cx);
    visual.simulate_event(FileDropEvent::Entered {
        position: covered,
        paths: ExternalPaths([SOURCE.into()].into_iter().collect()),
    });
    hover(&mut cx, handle, covered);
    update(&mut cx, handle, |shell, window, cx| {
        assert!(cx.has_active_drag(), "the native drag is held");
        assert!(shell.file_row_cue(0, window, cx).is_none());
    });
    crate::g2::file_ops::atomic_tests::advance(&mut cx, handle, 300);
    assert_eq!(
        asked_path(&mut cx, handle),
        None,
        "covered row must not spring"
    );

    hover(&mut cx, handle, beside);
    update(&mut cx, handle, |shell, window, cx| {
        assert_eq!(
            shell.file_row_cue(0, window, cx).map(|cue| cue.0),
            Some(row)
        );
    });
    crate::g2::file_ops::atomic_tests::advance(&mut cx, handle, 300);
    assert_eq!(asked_path(&mut cx, handle).as_deref(), Some(dest.as_str()));
}

#[test]
fn jobs_browse_native_drop_respects_the_card_frame() {
    let (mut cx, handle, mut received, covered, beside) = list_of_folders();
    let dest = folder_at(&mut cx, handle, beside);
    assert_ne!(folder_at(&mut cx, handle, covered), dest);

    native_offer(&mut cx, handle, covered, true);
    cx.run_until_parked();
    assert!(
        !std::iter::from_fn(&mut received).any(|line| line.contains(r#""c":"collisions""#)),
        "a drop on the Jobs card must not request a transfer"
    );
    assert_native_transfer(&mut cx, handle, &mut received, beside, &dest);
}

#[test]
fn jobs_browse_native_drop_reaches_the_breadcrumb_beside_the_card() {
    let (mut cx, handle, mut received, covered, _) = list_of_folders();
    let dest = "/files";
    update(&mut cx, handle, |shell, _, cx| {
        let path = format!("{dest}/child");
        shell.path_labels[0] = path.clone().into();
        shell.panes[0].as_mut().unwrap().path = path;
        cx.notify();
    });
    frame(&mut cx, handle);
    let beside = update(&mut cx, handle, |shell, _, cx| {
        let view = shell.chrome.view.as_ref().unwrap().read(cx).path.read(cx);
        let paint = view.paint.borrow();
        let strip = &view.strips[0];
        let index = strip.crumbs().iter().position(|c| c.path == dest).unwrap();
        assert!(strip.crumbs()[index].parent());
        let (left, width) = strip.extent(index).unwrap();
        let bounds = paint.strips[0].unwrap();
        let pad = crate::path::paint::strip_pad(false, &paint.scale());
        point(
            bounds.left() + px(pad + left + width / 2.),
            bounds.center().y,
        )
    });
    let jobs = bounds(&mut cx, handle, "op1-jobs");
    assert!(jobs.contains(&covered) && !jobs.contains(&beside));
    folder_at(&mut cx, handle, covered);
    native_offer(&mut cx, handle, covered, true);
    cx.run_until_parked();
    assert!(
        !std::iter::from_fn(&mut received).any(|line| line.contains(r#""c":"collisions""#)),
        "a drop on the Jobs card must not request a transfer"
    );
    assert_native_transfer(&mut cx, handle, &mut received, beside, dest);
}

fn assert_native_transfer(
    cx: &mut TestAppContext,
    handle: Handle,
    received: &mut impl FnMut() -> Option<String>,
    target: Point<Pixels>,
    dest: &str,
) {
    native_offer(cx, handle, target, true);
    cx.run_until_parked();
    let probe = std::iter::from_fn(&mut *received)
        .find(|line| line.contains(r#""c":"collisions""#))
        .expect("a drop beside the Jobs card requests a transfer");
    assert!(probe.contains(&format!(r#""dest":"{dest}""#)), "{probe}");
    let probe = flea::jsondoc::parse(&probe).unwrap();
    let id = probe
        .get("id")
        .and_then(flea::jsondoc::Json::as_f64)
        .unwrap();
    crate::g2::file_ops::atomic_tests::line(
        cx,
        handle,
        &format!(r#"{{"t":"collisions","id":{id},"total":0,"names":[],"mergeable":false}}"#),
    );
    let transfer = std::iter::from_fn(received)
        .find(|line| line.contains(r#""c":"transfer""#))
        .expect("the collision reply releases the transfer");
    assert!(
        transfer.contains(&format!(r#""dest":"{dest}""#)),
        "{transfer}"
    );
}

const SOURCE: &str = "/flea-jobs-drag-source/file.txt";

fn native_offer(cx: &mut TestAppContext, handle: Handle, at: Point<Pixels>, dropped: bool) {
    let uris = flea::ui_logic_file_clipboard::build_urilist(&[SOURCE.to_owned()]);
    update(cx, handle, |shell, window, cx| {
        shell.follow_file_drags(window, cx);
        assert!(router::shared(cx).land(&Native::new(
            window.window_handle().window_id().as_u64(),
            (f32::from(at.x), f32::from(at.y)),
            dropped,
            &[URILIST.to_owned()],
            &|mime| (mime == URILIST).then(|| Arc::from(uris.as_slice())),
            Some(NativeDragAction::Copy),
            false,
            false,
        )));
    });
}

fn hover(cx: &mut TestAppContext, handle: Handle, position: Point<Pixels>) {
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_event(FileDropEvent::Pending { position });
    visual.run_until_parked();
}

fn asked_path(cx: &mut TestAppContext, handle: Handle) -> Option<String> {
    update(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        host.nav.asked(&host.pane)
    })
}

fn list_row(cx: &mut TestAppContext, handle: Handle, at: Point<Pixels>) -> usize {
    update(cx, handle, |shell, _, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .input
            .hit(at)
            .expect("a painted List row")
    })
}

fn folder_at(cx: &mut TestAppContext, handle: Handle, at: Point<Pixels>) -> String {
    let index = list_row(cx, handle, at);
    update(cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_ref().unwrap();
        let row = host.pane.held.row(index).unwrap();
        assert!(row.dir);
        crate::navigation::history::join(&host.path, &row.name)
    })
}

fn list_of_folders() -> (
    TestAppContext,
    Handle,
    impl FnMut() -> Option<String>,
    Point<Pixels>,
    Point<Pixels>,
) {
    let (mut cx, handle, received) = open(View::List);
    update(&mut cx, handle, |shell, _, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let old = &host.pane.held;
        host.pane.held = Rc::new(crate::list::pane::Held {
            listing: old.listing,
            total: old.total,
            start: old.start,
            rows: old
                .rows
                .iter()
                .cloned()
                .enumerate()
                .map(|(index, mut row)| {
                    row.dir = true;
                    row.name = format!("child-{index}");
                    row
                })
                .collect(),
        });
    });
    start(&mut cx, handle);
    reset(&mut cx, handle);
    let jobs = bounds(&mut cx, handle, "op1-jobs");
    let covered = point(jobs.left() + px(12.), jobs.top() + px(12.));
    let beside = point(jobs.left() + px(5.), jobs.top() - px(30.));
    assert!(jobs.contains(&covered) && !jobs.contains(&beside));
    (cx, handle, received, covered, beside)
}
