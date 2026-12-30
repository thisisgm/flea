use super::{
    draw, folder, geometry, land,
    lifecycle::{assert_inside, edit, play_video},
    open, press, revision, saved_width, shown, DIVIDER_WIDTH, LIST_MIN_WIDTH, PREVIEW_MIN_WIDTH,
};
use crate::window::selection_preview::quality::RESIZE_QUIET_MS;
use crate::{state::Shell, window::selection_preview::RefinementMode};
use gpui::{
    point, px, size, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use std::time::Duration;

fn divider(cx: &mut VisualTestContext) -> Point<Pixels> {
    cx.debug_bounds("list-preview-divider").unwrap().center()
}

fn move_divider(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    draw(cx);
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    draw(cx);
}

fn resize_content(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let geometry = geometry(shell, cx);
    let rail = geometry.panes[0].x;
    let chrome = 700. - geometry.list_preview.unwrap().height;
    cx.simulate_resize(size(px(1600. + rail), px(540. + chrome)));
    draw(cx);
}

#[gpui::test]
fn list_preview_divider_escape_restores_the_width_without_saving(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"listWidth":40}"#,
    );
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    let before = geometry(&shell, &mut cx).list_preview;
    let rev = revision(&shell, &cx);
    let start = divider(&mut cx);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    move_divider(&mut cx, point(start.x - px(120.), start.y));
    assert_ne!(geometry(&shell, &mut cx).list_preview, before);

    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.drag.is_none()));
    assert!(!shell.read_with(&cx, |shell, _| shell.list_preview.hovered));
    assert_eq!(geometry(&shell, &mut cx).list_preview, before);
    release(&mut cx, point(start.x - px(120.), start.y));
    assert_eq!(revision(&shell, &cx), rev);
    assert_eq!(saved_width(&shell, &cx), 40.);
}

#[gpui::test]
fn list_preview_divider_respects_blocked_input_and_skips_an_already_default_reset(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"listWidth":45}"#,
    );
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    let before = geometry(&shell, &mut cx).list_preview;
    let rev = revision(&shell, &cx);
    let at = divider(&mut cx);
    let center = format!("{} {}", f32::from(at.x), f32::from(at.y));

    shell.update(&mut cx, |shell, _| shell.input.blocked = true);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.drag.is_none()));
    release(&mut cx, at);
    press(&mut cx, &center, 2);
    assert_eq!(geometry(&shell, &mut cx).list_preview, before);
    assert_eq!(saved_width(&shell, &cx), 45.);
    assert_eq!(revision(&shell, &cx), rev);

    shell.update(&mut cx, |shell, _| shell.input.blocked = false);
    press(&mut cx, &center, 2);
    draw(&mut cx);
    assert_eq!(revision(&shell, &cx), rev + 1);
    assert_eq!(saved_width(&shell, &cx), 0.);
    let at = divider(&mut cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.hovered));
    press(
        &mut cx,
        &format!("{} {}", f32::from(at.x), f32::from(at.y)),
        2,
    );
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.hovered));
    assert_eq!(revision(&shell, &cx), rev + 1);
    assert_eq!(saved_width(&shell, &cx), 0.);
}

#[gpui::test]
fn list_preview_divider_release_on_hit_zone_keeps_hover(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    resize_content(&shell, &mut cx);
    let start = divider(&mut cx);
    let end = point(start.x - px(64.), start.y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    move_divider(&mut cx, end);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.list_preview.drag.unwrap().live_width.is_some()
    }));
    let rev = revision(&shell, &cx);
    release(&mut cx, end);
    assert_eq!(revision(&shell, &cx), rev + 1);
    assert!(cx
        .debug_bounds("list-preview-divider")
        .unwrap()
        .contains(&end));
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.hovered));
}

#[gpui::test]
fn list_preview_divider_defers_live_video_refinement_and_keeps_transport_inside(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let player = play_video(&shell, &mut cx);
    resize_content(&shell, &mut cx);
    let view = shell.read_with(&cx, |shell, _| shell.selection_preview(0).unwrap());
    let mode = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.refinement_mode);
    let decoder_size = |cx: &VisualTestContext| {
        player.read_with(cx, |player, _| {
            let subject = player.subject.as_ref().unwrap();
            (subject.box_w, subject.box_h)
        })
    };
    let start = divider(&mut cx);
    let before = decoder_size(&cx);
    let items = [
        "column-preview-name",
        "column-preview-facts",
        "column-preview-transport",
    ];
    let layout = geometry(&shell, &mut cx);
    let min = point(px(layout.status.width - 2.), start.y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    for x in [start.x + px(50.), start.x + px(90.), min.x] {
        move_divider(&mut cx, point(x, start.y));
        assert_eq!(mode(&cx), RefinementMode::Deferred);
        assert_eq!(decoder_size(&cx), before);
    }
    assert_eq!(
        geometry(&shell, &mut cx).list_preview.unwrap().width,
        PREVIEW_MIN_WIDTH
    );
    assert_inside(&mut cx, &items);
    release(&mut cx, min);
    assert_eq!(mode(&cx), RefinementMode::Active);
    assert_eq!(decoder_size(&cx), before);
    cx.advance_clock(Duration::from_millis(RESIZE_QUIET_MS));
    draw(&mut cx);
    assert!(decoder_size(&cx).0 < before.0);

    let start = divider(&mut cx);
    let before = decoder_size(&cx);
    let max = point(px(layout.panes[0].x), start.y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    move_divider(&mut cx, max);
    assert_eq!(mode(&cx), RefinementMode::Deferred);
    assert_eq!(decoder_size(&cx), before);
    let rect = geometry(&shell, &mut cx).list_preview.unwrap();
    assert_eq!(
        (rect.width, rect.height),
        (1600. - LIST_MIN_WIDTH - DIVIDER_WIDTH, 540.)
    );
    assert_inside(&mut cx, &items);
    release(&mut cx, max);
    assert_eq!(mode(&cx), RefinementMode::Active);
    assert_eq!(decoder_size(&cx), before);
    cx.advance_clock(Duration::from_millis(RESIZE_QUIET_MS));
    draw(&mut cx);
    assert!(decoder_size(&cx).0 > before.0);
    assert_inside(&mut cx, &items);
}

#[gpui::test]
fn list_preview_folder_name_and_late_owner_fit_at_both_saved_width_stops(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![folder("photos"), folder("archives")],
        1,
    );
    resize_content(&shell, &mut cx);
    let preview_height = 540.;
    let layout = geometry(&shell, &mut cx);
    let min = layout.status.width - 2.;
    let max = layout.panes[0].x;
    let items = ["column-preview-name", "column-preview-facts"];
    for (index, (x, width)) in [
        (min, PREVIEW_MIN_WIDTH),
        (max, 1600. - LIST_MIN_WIDTH - DIVIDER_WIDTH),
    ]
    .into_iter()
    .enumerate()
    {
        super::set_cursor(&shell, &mut cx, index);
        draw(&mut cx);
        let (_, _, token) = shown(&shell, &cx);
        let start = divider(&mut cx);
        let end = point(px(x), start.y);
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
        move_divider(&mut cx, end);
        assert_inside(&mut cx, &items);
        release(&mut cx, end);
        let saved = geometry(&shell, &mut cx).list_preview.unwrap();
        assert_eq!((saved.width, saved.height), (width, preview_height));

        cx.simulate_resize(size(px(1100.), px(700.)));
        draw(&mut cx);
        resize_content(&shell, &mut cx);
        assert_eq!(geometry(&shell, &mut cx).list_preview, Some(saved));
        assert_inside(&mut cx, &items);
        assert!(cx.debug_bounds("column-preview-fact-3").is_none());
        edit(&shell, &mut cx, |shell, window, cx| {
            let owner =
                format!(r#"{{"t":"meta","row":{index},"token":{token},"owner":"local-user"}}"#);
            shell.receive(0, crate::backend::Event::Producer(owner), window, cx);
        });
        draw(&mut cx);
        assert_inside(
            &mut cx,
            &[
                "column-preview-fact-3",
                "column-preview-name",
                "column-preview-facts",
            ],
        );
    }
}

// The colour of the splitter's line itself, which is as wide as DIVIDER_WIDTH at the left of its hit zone.
fn line_ink(cx: &mut VisualTestContext) -> Option<gpui::Hsla> {
    let zone = cx.debug_bounds("list-preview-divider").unwrap();
    cx.update(|window, _| {
        let line = gpui::Bounds::new(zone.origin, size(px(DIVIDER_WIDTH), zone.size.height))
            .scale(window.scale_factor());
        let mut quads = window.painted_quads().into_iter();
        quads
            .find(|quad| quad.bounds == line)
            .and_then(|quad| quad.background.as_solid())
    })
}

#[gpui::test]
fn list_preview_divider_rests_as_a_hairline_and_lights_up_under_the_pointer(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    let dark = "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'";
    let light = "background='#fffcf0'\nforeground='#100f0f'\naccent='#205ea6'";
    for (name, text, high_contrast, strength) in [
        ("dark", dark, false, 0.12),
        ("light", light, false, 0.12),
        ("high contrast", dark, true, 1.),
    ] {
        let theme = crate::palette::Theme {
            high_contrast,
            ..crate::palette::Theme::from_text(text)
        };
        cx.update(|window, cx| {
            cx.set_global(theme);
            window.refresh();
        });
        let at = divider(&mut cx);
        let away = point(at.x - px(200.), at.y);
        cx.simulate_mouse_move(away, None, Modifiers::none());
        draw(&mut cx);
        let rest = theme.foreground.opacity(strength);
        assert_eq!(line_ink(&mut cx), Some(rest), "{name}, at rest");
        assert_ne!(rest, theme.accent_frame, "{name}");

        cx.simulate_mouse_move(at, None, Modifiers::none());
        draw(&mut cx);
        assert_eq!(
            line_ink(&mut cx),
            Some(theme.accent_frame),
            "{name}, hovered"
        );

        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        move_divider(&mut cx, point(at.x - px(60.), at.y));
        assert!(shell.read_with(&cx, |shell, _| shell.list_preview.drag.is_some()));
        assert_eq!(
            line_ink(&mut cx),
            Some(theme.accent_frame),
            "{name}, dragged"
        );
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
        assert_eq!(line_ink(&mut cx), Some(rest), "{name}, at rest again");
    }
}
