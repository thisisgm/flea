//! Floating close-chip Frame 1 synchronous paint and hover re-arming across swaps and expand toggles.
use super::ink_tests::{
    assert_chip_scene, assert_focused_chip, move_to, open_expanded_image_in_theme,
    quick_look_close_hovered, quick_look_hovered, quick_look_view,
};
use super::*;
use crate::g2::quick_look_overlay::Subject;
use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
use std::sync::Arc;

fn assert_frame_one_chip(
    cx: &mut gpui::VisualTestContext,
    rest_bounds: gpui::Bounds<gpui::Pixels>,
    look: crate::g2::quick_look_overlay::Look,
    focused: bool,
    hovered: bool,
    tag: &str,
) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        assert_chip_scene(window, rest_bounds, look, focused, hovered, false, tag);
    });
}

fn direct_cached_barless_swap(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    path: &Path,
) {
    let view = quick_look_view(shell, cx);
    view.update(cx, |ql, cx| {
        let path = path.to_path_buf();
        ql.open(
            Subject {
                name: "photo-2.png".into(),
                hidden: false,
                icon: "image-png".into(),
                mode: 0o100644,
                state: State::Image,
                shape: Shape::unknown(State::Image),
                body: Body::Image {
                    path: path.clone(),
                    w: 1200.,
                    h: 760.,
                },
            },
            false,
            cx,
        );
        let interim = Arc::new(gpui::RenderImage::from_bgra(2, 2, vec![255; 16]).unwrap());
        ql.picture_interim(path, interim, 1., cx);
        assert!(ql.is_revealed());
    });
}

fn assert_parked_rearmed(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    rest_bounds: gpui::Bounds<gpui::Pixels>,
    look: crate::g2::quick_look_overlay::Look,
    tag: &str,
) {
    assert_eq!(
        quick_look_hovered(shell, cx),
        Some(Hit::Close),
        "{tag}: parked pointer must re-arm Hit::Close"
    );
    assert!(
        quick_look_close_hovered(shell, cx),
        "{tag}: parked pointer must re-arm close_hovered"
    );

    // A 1 px pointer nudge inside the close chip keeps hover intact.
    move_to(cx, rest_bounds.center() + gpui::point(px(1.), px(0.)));
    assert_eq!(
        quick_look_hovered(shell, cx),
        Some(Hit::Close),
        "{tag}: 1 px move inside chip keeps Hit::Close"
    );
    assert!(
        quick_look_close_hovered(shell, cx),
        "{tag}: 1 px move inside chip keeps close_hovered"
    );

    // Tab selects focus+hover (secondary_focus[1], hovered=true, pressed=false).
    press(cx, "tab");
    draw(cx);
    assert_eq!(quick_look_focused(shell, cx), Some(Hit::Close));
    assert_focused_chip(
        cx,
        rest_bounds,
        look,
        &format!("{tag}/focus+hover"),
        true,
        false,
    );
}

#[gpui::test]
fn expanded_image_close_chip_rearms_hover_on_direct_cached_barless_swap(cx: &mut TestAppContext) {
    let first =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    let second =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="500"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &first.file);

        move_to(&mut cx, rest_bounds.center());
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(quick_look_close_hovered(&shell, &cx));

        // Direct cached barless image swap in one update while the pointer stays parked on pv1-close.
        direct_cached_barless_swap(&shell, &mut cx, &second.file);
        assert_eq!(quick_look_hovered(&shell, &cx), None);

        // Frame 1 immediately paints the opaque hovered fill and paired X ink before deferred on_hover runs.
        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            false,
            true,
            &format!("{name}/cached-swap/frame1"),
        );

        draw(&mut cx);
        assert_parked_rearmed(
            &shell,
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/cached-swap"),
        );
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn expanded_image_close_chip_rearms_hover_on_same_frame_double_expand_toggle(
    cx: &mut TestAppContext,
) {
    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &svg_file.file);

        move_to(&mut cx, rest_bounds.center());
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(quick_look_close_hovered(&shell, &cx));

        // Double expand toggle before the next draw while the pointer stays parked on pv1-close.
        let view = quick_look_view(&shell, &cx);
        view.update(&mut cx, |ql, cx| {
            ql.action("expand", cx);
            ql.action("expand", cx);
            assert!(ql.is_expanded());
        });
        assert_eq!(quick_look_hovered(&shell, &cx), None);

        // Frame 1 immediately paints the opaque hovered fill and paired X ink before deferred on_hover runs.
        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            false,
            true,
            &format!("{name}/double-expand/frame1"),
        );

        draw(&mut cx);
        assert_parked_rearmed(
            &shell,
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/double-expand"),
        );
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn expanded_image_close_chip_frame_one_stays_resting_when_pointer_moved_away(
    cx: &mut TestAppContext,
) {
    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &svg_file.file);

        move_to(&mut cx, rest_bounds.center());
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));

        // Collapse, move the pointer away while unmounted, and re-expand before Frame 1.
        press(&mut cx, "e");
        draw(&mut cx);
        assert!(cx.debug_bounds("pv1-close").is_none());
        move_to(&mut cx, gpui::point(px(600.), px(380.)));
        let view = quick_look_view(&shell, &cx);
        view.update(&mut cx, |ql, cx| {
            ql.action("expand", cx);
            assert!(ql.is_expanded());
        });

        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            false,
            false,
            &format!("{name}/moved-away/frame1-rest"),
        );

        // Tab paints plain focus (secondary_focus[0]), not focus+hover.
        view.update(&mut cx, |ql, cx| {
            ql.action("focusNext", cx);
        });
        assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            true,
            false,
            &format!("{name}/moved-away/frame1-focus"),
        );
        assert_eq!(quick_look_hovered(&shell, &cx), None);
        assert!(!quick_look_close_hovered(&shell, &cx));
        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn expanded_image_close_chip_focused_frame_one_uses_focus_hover_pair_after_swap_and_toggle(
    cx: &mut TestAppContext,
) {
    let first =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    let second =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="500"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &first.file);

        move_to(&mut cx, rest_bounds.center());
        press(&mut cx, "tab");
        assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/initial-focus+hover"),
            true,
            false,
        );

        // Same-frame double expand toggle and focus in keyboard modality while pointer stays parked.
        let view = quick_look_view(&shell, &cx);
        view.update(&mut cx, |ql, cx| {
            ql.action("expand", cx);
            ql.action("expand", cx);
            ql.action("focusNext", cx);
            assert!(ql.is_expanded());
        });
        assert!(cx.update(|window, _| window.last_input_was_keyboard()));
        assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
        assert_eq!(quick_look_hovered(&shell, &cx), None);
        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            true,
            true,
            &format!("{name}/focused-double-expand/frame1"),
        );
        draw(&mut cx);
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));

        // Direct cached barless swap and focus in keyboard modality while pointer stays parked.
        direct_cached_barless_swap(&shell, &mut cx, &second.file);
        view.update(&mut cx, |ql, cx| {
            ql.action("focusNext", cx);
        });
        assert!(cx.update(|window, _| window.last_input_was_keyboard()));
        assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
        assert_eq!(quick_look_hovered(&shell, &cx), None);
        assert_frame_one_chip(
            &mut cx,
            rest_bounds,
            look,
            true,
            true,
            &format!("{name}/focused-cached-swap/frame1"),
        );
        draw(&mut cx);
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        close(&shell, &mut cx);
    }
}
