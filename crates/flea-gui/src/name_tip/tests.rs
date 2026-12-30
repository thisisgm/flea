//! Arbitration and work receipts for the real overlay, independent of elapsed wall time.
use super::*;
use gpui::{point, px, size};

#[derive(Default)]
pub(crate) struct Probe(pub(super) RefCell<std::rc::Weak<RefCell<State>>>);
impl gpui::Global for Probe {}

pub(crate) fn diagnostic(
    shell: &crate::state::Shell,
    window: &gpui::Window,
    cx: &gpui::App,
) -> String {
    let owner = cx.global::<Probe>().0.borrow().upgrade().unwrap();
    let owner = owner.borrow();
    let host = shell.panes[0].as_ref().unwrap();
    let mut tracks = Vec::new();
    if let Some(columns) = &host.columns {
        for track in columns.area.tracks().iter() {
            if let Some(paint) = columns.painters.get(track.slot) {
                let paint = paint.borrow();
                if let Some(drawn) = &paint.drawn {
                    tracks.push(format!(
                        "{:?}:enabled={},hit={},current={},listing={:?},candidate={}",
                        track.slot,
                        drawn.view().enabled,
                        drawn.bounds.contains(&window.mouse_position()),
                        Rc::ptr_eq(&drawn.tracks, columns.area.tracks()),
                        drawn.held.as_ref().map(|held| held.listing),
                        super::columns::candidate(
                            &paint,
                            window.mouse_position(),
                            host.pane.held.listing,
                            window.viewport_size().width - px(14.),
                            1
                        )
                        .is_some()
                    ));
                }
            }
        }
    }
    format!("active={} mouse={:?} owner_pointer={:?} pressed={} suppressed={} source={} blocked={} busy={} flash={} tracks={tracks:?}",
        window.is_window_active(), window.mouse_position(), owner.pointer, owner.pressed,
        owner.suppressed, shell.name_tip_candidate(window, cx).is_some(), shell.input_blocked(cx),
        host.pane.busy(), shell.flash_covers(0))
}

pub(crate) fn receipt(cx: &gpui::App) -> (bool, usize, usize, bool) {
    let owner = cx
        .global::<Probe>()
        .0
        .borrow()
        .upgrade()
        .expect("mounted tip owner");
    let owner = owner.borrow();
    (
        owner.shaped.is_some(),
        owner.names_shaped,
        owner.tips_built,
        owner.timer.is_some(),
    )
}

pub(crate) fn assert_foreground(cx: &gpui::App) {
    let owner = cx.global::<Probe>().0.borrow().upgrade().unwrap();
    let owner = owner.borrow();
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    assert_eq!(owner.candidate.as_ref().unwrap().ink, theme.foreground);
}

fn candidate() -> Candidate {
    let row = Bounds::new(point(px(46.), px(31.)), size(px(700.), px(31.)));
    let theme = crate::palette::Theme::default();
    Candidate {
        identity: (1, 2, 0, 3),
        epoch: 2,
        name: "long-name.md".into(),
        arrow: None,
        font: gpui::font("monospace"),
        size: px(14.),
        row,
        hit: row,
        clip: row,
        text_x: px(46.),
        height: px(23.),
        pad: px(7.),
        ground: theme.background,
        ink: theme.foreground,
        framed: true,
        hair: theme.foreground.opacity(0.12),
    }
}

#[test]
fn fits_means_no_tip_even_with_ellipsis_in_the_real_name() {
    assert!(!cut("fits.md", "fits.md", px(50.), px(50.)));
    assert!(!cut("fits.md", "fits.md", px(50.005), px(50.)));
    assert!(!cut(
        "real\u{2026}name",
        "real\u{2026}name",
        px(50.),
        px(100.)
    ));
    assert!(!cut("", "", px(0.), px(0.)));
    assert!(cut("long-name.md", "lo\u{2026}md", px(45.), px(50.)));
    assert!(cut("wide", "wide", px(60.), px(50.)));
}

#[test]
fn one_owner_replaces_the_candidate_and_never_keeps_stale_work() {
    let mut owner = State::default();
    assert!(owner.reconcile(Some(candidate())));
    owner.ready = true;
    assert!(!owner.reconcile(Some(candidate())));
    let mut other = candidate();
    other.identity.0 += 1;
    assert!(!owner.reconcile(Some(other)));
    assert!(!owner.ready);
    assert!(owner.shaped.is_none());
    assert!(owner.suppressed);
    assert!(!owner.reconcile(None));
    assert!(owner.candidate.is_none());
}

#[test]
fn dismissal_retires_pending_work_until_a_real_pointer_move() {
    let mut owner = State::default();
    let point = point(px(70.), px(45.));
    owner.moved(point, false);
    owner.reconcile(Some(candidate()));
    owner.ready = true;
    owner.dismiss();
    assert!(!owner.reconcile(Some(candidate())));
    assert!(owner.candidate.is_none() && !owner.ready && owner.timer.is_none());
    assert!(!owner.moved(point, false));
    assert!(owner.moved(point + point_offset(), false));
    assert!(owner.reconcile(Some(candidate())));
    owner.moved(point, true);
    assert!(!owner.reconcile(Some(candidate())));
}

fn point_offset() -> gpui::Point<Pixels> {
    point(px(1.), px(0.))
}

// Corner radii of every painted quad that covers the shown plate, at one compositor rounding.
pub(crate) fn plate_radii(cx: &mut gpui::VisualTestContext, rounding: f32) -> Vec<f32> {
    cx.update(|_, cx| cx.set_global(crate::compositor::Corner(rounding)));
    let (scale, quads) = crate::presentation::frame_gate::capture(cx);
    let plate = cx.update(|_, cx| {
        let owner = cx
            .global::<Probe>()
            .0
            .borrow()
            .upgrade()
            .expect("mounted tip owner");
        let owner = owner.borrow();
        let tip = owner.candidate.as_ref().expect("shown tip");
        let y = tip.row.top() + (tip.row.size.height - tip.height) / 2.;
        gpui::Bounds::from_corners(
            point(tip.text_x - tip.pad - px(1.), y),
            point(tip.row.right(), y + tip.height),
        )
    });
    quads
        .iter()
        .filter(|quad| quad.bounds == plate.scale(scale))
        .flat_map(|quad| {
            let radii = quad.corner_radii;
            [
                radii.top_left,
                radii.top_right,
                radii.bottom_left,
                radii.bottom_right,
            ]
            .map(|radius| radius.0 / scale)
        })
        .collect()
}

#[test]
fn issue_719_list_and_columns_tips_right_align_narrow_rtl_runs() {
    use crate::{
        columns::geometry::{cells_in, Slot},
        window::{columns_tests::host, dispatch::test_shell, startup::View},
    };

    let mut cx = host::context();
    let settings = concat!(
        r#""keys":"default","view":"list","#,
        r#""columnWidths":{"size":300,"date":300}"#,
    );
    let (shell, mut cx) = test_shell::open_root_with(&mut cx, settings, None);
    let long = "-long-file-name".repeat(3);
    let names = [format!("a{long}.txt"), format!("\u{5d0}{long}.txt")];
    let rows = names
        .iter()
        .map(|name| {
            let mut row = host::row(name, false);
            row.link = Some("target.txt".into());
            row
        })
        .collect();
    test_shell::land(&shell, &mut cx, "/files", rows, 1);

    for view in [View::List, View::Columns] {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.set_view(view, window, cx);
                if view == View::Columns {
                    host::settle(shell, window, cx);
                }
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
            let pane = shell.read(cx).panes[0].as_ref().unwrap();
            let right = window.viewport_size().width - px(14.);
            for (index, name) in names.iter().enumerate() {
                let (candidate, left) = if view == View::List {
                    let state = pane.list.borrow();
                    let drawn = &state.drawn;
                    let left = drawn.bounds.left() + px(drawn.layout.name.x);
                    let y = drawn.grow.top(index, drawn.metrics.row) - drawn.scroll_y
                        + drawn.metrics.row / 2.;
                    let at = point(left + px(1.), drawn.bounds.top() + px(y));
                    let tip = list_candidate(&state, at, pane.pane.held.listing, right, 1)
                        .expect("the clipped List name has a tip");
                    assert_eq!(tip.arrow, Some(name.len()));
                    assert_eq!(tip.name, format!("{name} -> target.txt"));
                    (tip, left)
                } else {
                    let tracks = pane.columns.as_ref().unwrap();
                    let paint = tracks.painters.get(Slot::Active).unwrap().borrow();
                    let drawn = paint.drawn.as_ref().unwrap();
                    let width = f32::from(drawn.bounds.size.width);
                    let cells = cells_in(width, &drawn.metrics, true, false, drawn.size_w);
                    let left = drawn.bounds.left() + px(cells.name_x);
                    let top = drawn.grow.top(index, drawn.row_height) - drawn.scroll;
                    let y = top + drawn.band / 2.;
                    let at = point(left + px(1.), drawn.bounds.top() + px(y));
                    let tip = columns::candidate(&paint, at, pane.pane.held.listing, right, 1)
                        .expect("the clipped Columns name has a tip");
                    assert_eq!(tip.arrow, None);
                    assert_eq!(&tip.name, name);
                    (tip, left)
                };
                assert_eq!(candidate.text_x, left);
                let run = element::prepare(&candidate, window);
                let line = run.run.line();
                let width = line.width;
                let projection = crate::row::filename::Label::new(&candidate.name, candidate.arrow);
                assert_eq!(line.len, projection.display(&candidate.name).0.len());
                let right = candidate.row.right() - candidate.pad - px(1.);
                assert!(width > candidate.hit.size.width);
                assert!(right - left - width > px(1.));
                let x = element::text_x(&candidate, width);
                if index == 0 {
                    assert_eq!(x, left);
                } else {
                    assert!(x > left + px(1.));
                    assert!(f32::from(x + width - right).abs() < 0.01);
                }
            }
        });
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn columns_tip_follows_the_name_into_the_room_of_a_hidden_size() {
    use crate::{
        columns::geometry::Slot,
        window::{columns_tests::host, dispatch::test_shell, startup::View},
    };

    let long = format!("{}.txt", "long-file-name-".repeat(6));
    let whole = "01-readme.md";
    for mode in ["size", "items"] {
        let mut cx = host::context();
        let settings = format!(r#""keys":"default","view":"columns","folderSize":"{mode}""#);
        let (shell, mut cx) = test_shell::open_root_with(&mut cx, &settings, None);
        let rows = vec![host::row(&long, false), host::row(whole, false)];
        test_shell::land(&shell, &mut cx, "/files", rows, 1);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.set_view(View::Columns, window, cx);
                host::settle(shell, window, cx);
            });
        });
        for width in [560., 640.] {
            cx.simulate_resize(size(px(width), px(700.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx);
                let pane = shell.read(cx).panes[0].as_ref().unwrap();
                let tracks = pane.columns.as_ref().unwrap();
                let paint = tracks.painters.get(Slot::Active).unwrap().borrow();
                let drawn = paint.drawn.as_ref().unwrap();
                assert!(!drawn.shows_size, "{width}px {mode}");
                let left = drawn.bounds.left() + px(drawn.metrics.label_x());
                let right = drawn.bounds.right() - px(drawn.metrics.lane + drawn.metrics.pad);
                let tip = |index: usize, x: Pixels| {
                    let top = drawn.grow.top(index, drawn.row_height) - drawn.scroll;
                    let y = drawn.bounds.top() + px(top + drawn.band / 2.);
                    let edge = window.viewport_size().width;
                    columns::candidate(&paint, point(x, y), pane.pane.held.listing, edge, 1)
                };
                for x in [left + px(1.), right - px(1.)] {
                    let found = tip(0, x).map(|tip| tip.name);
                    assert_eq!(found.as_ref(), Some(&long), "{width}px {mode}");
                }
                let run = paint.prepared(1).unwrap().name(false).line().width;
                assert!(run < right - left, "{width}px {mode} draws the name whole");
                assert!(tip(1, left + px(1.)).is_none(), "{width}px {mode}");
            });
        }
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}
