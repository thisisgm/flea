use super::*;
use crate::{
    backend::Event as BackendEvent, list::pane::ROW_HEIGHT, window::dispatch::test_shell::land_on,
};
use flea::protocol::{Reply, RowFacts};
use std::time::Duration;

fn numbered_rows(start: usize, count: usize, changed: Option<(usize, &str)>) -> Vec<RowFacts> {
    (start..start + count)
        .map(|i| {
            let source = match changed {
                Some((target, replacement)) if target == i => replacement.to_owned(),
                _ => format!("1:{}:32768", 1000 + i),
            };
            RowFacts {
                name: format!("{i:06}"),
                source: Some(source),
                ..RowFacts::default()
            }
        })
        .collect()
}

fn setup_overlapping_window(
    cx: &mut TestAppContext,
    marks: &[usize],
) -> (Entity<Shell>, VisualTestContext, usize, usize, usize) {
    let (shell, mut vcx) = open_root(cx, "default");
    let first = shell.read_with(&vcx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .pane
            .swap
            .pending
            .as_ref()
            .unwrap()
            .first
    });
    let target = first - 40;
    land_on(
        &shell,
        &mut vcx,
        0,
        "/files",
        numbered_rows(0, first, None),
        1000,
        1,
    );
    let (start, count) = shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let visible = host.pane.visible_rows();
        host.pane.clock.use_manual();
        host.pane.clock.advance_manual(Duration::from_millis(100));
        host.pane.cursor = target;
        if !marks.is_empty() {
            *host.selected = marks.iter().map(|&offset| target + offset).collect();
            host.input.selection.sync(&host.selected);
        }
        let scroll_row = first.saturating_sub(visible + 15);
        host.pane.scroll_to(scroll_row as f32 * ROW_HEIGHT);
        host.pane
            .wanted_window()
            .expect("overlapping same-listing window request")
    });
    assert!(start <= target && target + 1 < start + count);
    let _ = sent();
    (shell, vcx, target, start, count)
}

fn deliver_same_listing_window(
    shell: &Entity<Shell>,
    vcx: &mut VisualTestContext,
    start: usize,
    rows: Vec<RowFacts>,
) {
    vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            let answer = BackendEvent::test_answer(
                Reply::Rows {
                    start,
                    rows,
                    listing: 1,
                },
                pane,
            );
            shell.receive(0, answer, window, cx);
        });
    });
    vcx.run_until_parked_with_frame();
}

#[gpui::test]
fn loop4_r4_same_listing_window_replacement_disarms_gui_dd(cx: &mut TestAppContext) {
    // 1. Cursor row replaced with a different source in an accepted same-listing window.
    let (shell, mut vcx, target, start, count) = setup_overlapping_window(cx, &[]);
    vcx.simulate_keystrokes("d");
    assert!(shell.read_with(&vcx, |s, _| s.operations.fileops.armed_at() > 0));
    let _ = sent();

    deliver_same_listing_window(
        &shell,
        &mut vcx,
        start,
        numbered_rows(start, count, Some((target, "1:999999:32768"))),
    );
    shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.pane.held.listing, 1);
        assert_eq!(host.pane.cursor, target);
        host.pane.clock.advance_manual(Duration::from_millis(200));
    });
    let _ = sent();
    vcx.simulate_keystrokes("d");
    assert!(
        sent().iter().all(|line| !line.contains(r#""c":"trash""#)),
        "same-listing window with a different cursor source must not trash"
    );

    // 2. Marked set where one marked row changes source in an accepted same-listing window.
    let (shell, mut vcx, target, start, count) = setup_overlapping_window(cx, &[0, 1]);
    vcx.simulate_keystrokes("d");
    assert!(shell.read_with(&vcx, |s, _| s.operations.fileops.armed_at() > 0));
    let _ = sent();

    deliver_same_listing_window(
        &shell,
        &mut vcx,
        start,
        numbered_rows(start, count, Some((target + 1, "1:888888:32768"))),
    );
    shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.pane.held.listing, 1);
        assert_eq!(*host.selected, vec![target, target + 1]);
        host.pane.clock.advance_manual(Duration::from_millis(200));
    });
    let _ = sent();
    vcx.simulate_keystrokes("d");
    assert!(
        sent().iter().all(|line| !line.contains(r#""c":"trash""#)),
        "same-listing window with a changed marked source must not trash"
    );

    // 3. Control: same-listing window keeping identical source preserves the dd arm.
    let (shell, mut vcx, _target, start, count) = setup_overlapping_window(cx, &[]);
    vcx.simulate_keystrokes("d");
    let _ = sent();

    deliver_same_listing_window(&shell, &mut vcx, start, numbered_rows(start, count, None));
    shell.update(&mut vcx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert_eq!(host.pane.held.listing, 1);
        host.pane.clock.advance_manual(Duration::from_millis(200));
    });
    let _ = sent();
    vcx.simulate_keystrokes("d");
    assert!(
        sent().iter().any(|line| line.contains(r#""c":"trash""#)),
        "same-listing window with unchanged source still confirms dd"
    );
}
