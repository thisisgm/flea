//! The Trash list Element drawn in a real window: columns, grounds, shaping once, and the generic icon on image rows.
use super::board::{HOVER, WASH};
use super::elide;
use super::list::columns;
use super::pane::TrashPane;
use super::tests::{ink, opened, row, sent};
use crate::list::bench::real_cx;
use gpui::{prelude::*, Hsla, TestAppContext, WindowHandle};
use std::{cell::RefCell, time::Duration};

type PaintedInk = (&'static str, Hsla);

thread_local! {
    static PAINTED_INKS: RefCell<Option<Vec<PaintedInk>>> = const { RefCell::new(None) };
}

pub(super) fn record_ink(role: &'static str, ink: Hsla) {
    PAINTED_INKS.with_borrow_mut(|inks| {
        if let Some(inks) = inks {
            inks.push((role, ink));
        }
    });
}

fn draw(cx: &mut TestAppContext, window: WindowHandle<TrashPane>) {
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

#[test]
fn trash_columns_follow_the_board() {
    assert_eq!(
        columns(&super::board::Board::default(), 908.),
        (42., 489., 540., 759.),
        "14 pad, 19 slot, 9 gaps, Original Location 210, Deleted 135, 14 end"
    );
    assert_eq!(
        columns(&super::board::Board::default(), 100.).1,
        0.,
        "a narrow pane gives the name nothing rather than overlap"
    );
    assert_eq!(elide::right("old-draft.txt", 20), "old-draft.txt");
    assert_eq!(
        elide::right("old-draft.txt", 6),
        "old-d\u{2026}",
        "a name keeps its head"
    );
    assert_eq!(
        elide::left("/fx/v/work/Code", 8),
        "\u{2026}rk/Code",
        "a location keeps its tail"
    );
    assert_eq!(elide::left("/fx", 0), "", "no room draws nothing");
}

#[test]
fn trash_rows_ground_as_the_boards_draw_them() {
    let mut cx = real_cx();
    let (window, _) = opened(
        &mut cx,
        &[row("a.txt", None), row("b.txt", None), row("c.txt", None)],
    );
    let ink = ink();
    window
        .update(&mut cx, |pane, _, cx| {
            let paint = pane.paint.borrow();
            assert_eq!(
                paint.ground(0),
                Some(ink.accent.opacity(WASH)),
                "trash: the cursor on a marked row draws the rung alone"
            );
            assert_eq!(paint.ground(1), None, "an unmarked row draws no ground");
            drop(paint);
            pane.action("extendDown", false, cx);
            cx.set_global(crate::list::hover_wash::HoverWash(true));
            pane.hover(Some(2), cx);
            let paint = pane.paint.borrow();
            assert_eq!(
                paint.ground(0),
                Some(ink.foreground.opacity(0.35)),
                "a marked row off the cursor takes the list pane's translucent marked plate"
            );
            assert_eq!(
                paint.ground(1),
                Some(ink.accent.opacity(WASH)),
                "the cursor row's rung"
            );
            assert_eq!(
                paint.ground(2),
                Some(ink.foreground.opacity(HOVER)),
                "the pointer's 8% wash under Highlight on hover"
            );
            drop(paint);
            pane.click_row(2, false, cx);
            let paint = pane.paint.borrow();
            assert_eq!(
                (paint.ground(0), paint.ground(1), paint.cursor),
                (None, None, 2),
                "a plain click marks its row alone"
            );
            assert_eq!(
                paint.ground(2),
                Some(ink.accent.opacity(WASH)),
                "and the pointer wash gives way to the rung"
            );
        })
        .unwrap();
    draw(&mut cx, window);
    draw(&mut cx, window);
    window
        .update(&mut cx, |pane, _, _| {
            let paint = pane.paint.borrow();
            assert_eq!(paint.painted, [0, 1, 2], "every held visible row paints");
            assert_eq!(paint.shapes, 3, "each row is shaped once across frames");
        })
        .unwrap();
}

#[test]
fn a_trash_image_row_keeps_the_generic_icon() {
    let mut cx = real_cx();
    let (window, calls) = opened(
        &mut cx,
        &[
            row("a.png", Some("/fixture/a.png")),
            row("b.png", Some("/fixture/b.png")),
        ],
    );
    cx.executor().advance_clock(Duration::from_millis(70));
    cx.run_until_parked();
    let asks = sent(&calls)
        .into_iter()
        .filter(|line| line.contains(r#""c":"trashthumb""#))
        .count();
    assert_eq!(asks, 0, "no Trash row asks for a thumbnail");
    draw(&mut cx, window);
    window
        .update(&mut cx, |pane, _, _| {
            assert!(
                pane.paint.borrow().drawn_images.is_empty(),
                "every image row draws the generic icon"
            );
        })
        .unwrap();
}

#[test]
fn clearing_the_last_mark_preserves_the_keyboard_cursor() {
    let mut cx = real_cx();
    let (window, _) = opened(&mut cx, &[row("a.txt", None), row("b.txt", None)]);
    let ink = ink();
    window
        .update(&mut cx, |pane, _, cx| {
            assert_eq!(
                pane.paint.borrow().ground(0),
                Some(ink.accent.opacity(WASH))
            );
            pane.action("toggleSelect", false, cx);
            assert_eq!(
                pane.view().selected_count(),
                0,
                "v unmarks the only marked row"
            );
            let paint = pane.paint.borrow();
            assert_eq!(
                (paint.ground(0), paint.edge_at(0)),
                (Some(ink.accent.opacity(WASH)), true),
                "the cursor survives clearing selection"
            );
            drop(paint);
            pane.action("cursorDown", false, cx);
            let next = pane.paint.borrow();
            assert!(!next.edge_at(0) && next.edge_at(1));
        })
        .unwrap();
}

#[test]
fn ey405_a_marked_row_under_its_menu_keeps_the_readable_marked_plate() {
    let mut cx = real_cx();
    let (window, _) = opened(&mut cx, &[row("a.txt", None), row("b.txt", None)]);
    let ink = ink();
    window
        .update(&mut cx, |pane, _, cx| {
            pane.right_click(Some(0), 40., 80., cx);
            assert!(pane.menu_open);
            assert_eq!(
                pane.paint.borrow().ground(0),
                Some(ink.foreground.opacity(0.35)),
                "trash-menu: the row keeps the list's translucent marked plate while its menu is open"
            );
        })
        .unwrap();
}

#[test]
fn trash_chrome_and_list_paint_translucent_listing_grounds() {
    use crate::window::glass::{assert_translucent_ground, test_translucent};

    let mut cx = real_cx();
    let (handle, _) = opened(&mut cx, &[row("a.txt", None)]);
    handle
        .update(&mut cx, |_, window, cx| {
            test_translucent(window, cx, crate::palette::Theme::default())
        })
        .unwrap();
    draw(&mut cx, handle);
    handle
        .update(&mut cx, |pane, window, _| {
            let ink = pane.paint.borrow().ink;
            assert_translucent_ground(window, ink.background);
            assert_translucent_ground(window, ink.surface);
        })
        .unwrap();
}

#[test]
fn trash_glassy_grounds_cover_strip_and_header_hairlines() {
    use super::ink::Ink;
    use crate::list::Palette;
    use crate::window::glass::test_glassy;
    use gpui::{point, px};

    let mut cx = real_cx();
    let (handle, _) = opened(&mut cx, &[row("a.txt", None)]);
    let theme = handle
        .update(&mut cx, |pane, window, cx| {
            let theme = test_glassy(
                window,
                cx,
                "background='#1a1b26'\ndark_background='#16161e'\nforeground='#a9b1d6'",
            );
            let palette = Palette::inherited(&window.text_style(), theme);
            let mut paint = pane.paint.borrow_mut();
            paint.ink = Ink::from_palette(&palette, theme.chrome(), paint.ink.radius);
            theme
        })
        .unwrap();
    draw(&mut cx, handle);
    handle
        .update(&mut cx, |pane, window, _| {
            let board = pane.board();
            let quads = window.painted_quads();
            let alpha = f32::from(theme.glass.wanted_list_alpha) / 255.;
            for (y, ground) in [
                (board.strip_h - 0.5, theme.chrome()),
                (board.strip_h + board.header_h - 0.5, theme.background),
            ] {
                let at = point(px(500.), px(y)).scale(window.scale_factor());
                assert!(
                    quads.iter().any(|quad| {
                        quad.bounds.contains(&at)
                            && quad.content_mask.bounds.contains(&at)
                            && quad.background.as_solid() == Some(ground.opacity(alpha))
                    }),
                    "the Listing backdrop covers the hairline at y={y}"
                );
            }
        })
        .unwrap();
}

#[test]
fn trash_glassy_lifts_row_header_and_toolbar_inks() {
    use super::ink::Ink;
    use crate::list::Palette;
    use crate::window::glass::{producers, test_glassy};

    let mut cx = real_cx();
    let (handle, _) = opened(&mut cx, &[row("a.txt", None), row("b.txt", None)]);
    let (expected, header, up) = handle
        .update(&mut cx, |pane, window, cx| {
            let theme = test_glassy(
                window,
                cx,
                concat!(
                    "background='#1a1b26'\ndark_background='#16161e'\n",
                    "foreground='#838bb1'\nmuted='#5c607e'"
                ),
            );
            let palette = Palette::inherited(&window.text_style(), theme);
            let mut paint = pane.paint.borrow_mut();
            let ink = Ink::from_palette(&palette, theme.chrome(), paint.ink.radius);
            paint.ink = ink;
            let lifted = producers::chrome_theme(window, cx);
            let header = |metadata| {
                crate::palette::header_ink(
                    ink.background,
                    ink.foreground,
                    metadata,
                    paint.board.header_h,
                )
            };
            let label = header(lifted.metadata);
            assert_ne!(label, header(ink.metadata));
            assert_ne!(lifted.foreground, ink.foreground);
            assert_ne!(lifted.muted_frame, ink.muted_frame);
            let disabled = producers::text_ink(ink.controls.disabled_ink, window, cx);
            (lifted.foreground, label, disabled)
        })
        .unwrap();

    PAINTED_INKS.set(Some(Vec::new()));
    draw(&mut cx, handle);
    let painted = PAINTED_INKS.take().unwrap();
    for (role, color) in [
        ("toolbar", expected),
        ("trash-back", expected),
        ("trash-up", up),
        ("trash-restore", expected),
        ("trash-empty", expected),
        ("header", header),
    ] {
        assert_eq!(
            painted.iter().find(|(key, _)| *key == role),
            Some(&(role, color)),
            "{role}"
        );
    }
    let row_names: Vec<_> = painted
        .iter()
        .filter_map(|(role, color)| (*role == "row name").then_some(*color))
        .collect();
    assert_eq!(row_names.len(), 2, "both Trash names painted");
    assert_eq!(row_names[1], expected, "unmarked Trash filename");
}

#[test]
fn issue_719_trash_name_strips_bidi_override_controls() {
    let plain_rtl = "\u{5d0}";
    assert!(matches!(
        super::list::trash_name(plain_rtl, 40),
        std::borrow::Cow::Borrowed(shown) if shown == plain_rtl
    ));
    let spoof = "photo\u{202e}gpj.exe";
    assert_eq!(super::list::trash_name(spoof, 40), "photogpj.exe");
    let rtl = "\u{5d0}\u{202e}gpj.exe";
    assert!(!super::list::trash_name(rtl, 40).contains('\u{202e}'));
}

#[test]
fn issue_719_trash_location_strips_bidi_override_controls() {
    assert!(matches!(
        super::list::trash_location("/tmp/plain.txt", 40),
        std::borrow::Cow::Borrowed("/tmp/plain.txt")
    ));
    assert_eq!(
        super::list::trash_location("/tmp/photo\u{202e}gpj.exe", 40),
        "/tmp/photogpj.exe"
    );
    assert_eq!(
        super::list::trash_location("/\u{202e}\u{202e}\u{202e}abc.exe", 8),
        "/abc.exe"
    );
    let rtl = super::list::trash_location("/tmp/\u{5d0}\u{202e}.mkv", 40);
    assert!(!rtl.contains('\u{202e}'), "{rtl:?}");
    assert!(rtl.contains(".mkv"), "{rtl:?}");
}
