//! Paired fill and X ink contrast across focus, focus+hover, and held press on Quick Look close chip.
use super::*;
use crate::theme_gate::contrast::contrast;

pub(super) fn assert_chip_scene(
    window: &gpui::Window,
    rest_bounds: gpui::Bounds<gpui::Pixels>,
    look: crate::g2::quick_look_overlay::Look,
    focused: bool,
    hovered: bool,
    pressed: bool,
    tag: &str,
) {
    let bounds = window.debug_bounds("pv1-close").expect("close chip");
    assert_eq!(bounds, rest_bounds, "{tag}: 0 px shift");
    let want = crate::controls::button_paint(
        look.controls,
        flea::ui_logic_file_ops::card::ButtonState {
            focused,
            hovered,
            pressed,
            ..Default::default()
        },
    );
    let want_ground = if !focused && !hovered && !pressed {
        want.ground.opacity(0.92)
    } else {
        want.ground
    };
    let want_ink = if focused || hovered || pressed {
        want.label
    } else {
        look.foreground
    };
    let scale = window.scale_factor();
    let chip = bounds.scale(scale);
    let quads = chip_quads(window, bounds);
    let fill = quads
        .iter()
        .filter_map(|q| q.background.as_solid())
        .rfind(|c| c.a > 0.)
        .unwrap_or_else(|| panic!("{tag}: missing chip quad"));
    assert_eq!(fill, want_ground, "{tag}: paired fill");
    if focused {
        assert!(
            quads
                .iter()
                .all(|q| q.border_widths == gpui::Edges::all(gpui::ScaledPixels(0.))),
            "{tag}: zero border (R1)"
        );
    } else {
        assert!(
            quads
                .iter()
                .any(|q| q.border_widths == gpui::Edges::all(gpui::ScaledPixels(scale))),
            "{tag}: unfocused 1 px border"
        );
    }
    let sprite = window
        .rendered_scene()
        .monochrome_sprites
        .iter()
        .rev()
        .find(|s| chip.contains(&s.bounds.center()))
        .unwrap_or_else(|| panic!("{tag}: missing X sprite"));
    assert_eq!(sprite.color, want_ink, "{tag}: paired ink");
    if focused || hovered || pressed {
        let ratio = contrast(sprite.color, fill);
        assert!(ratio >= 7.05, "{tag}: contrast {ratio:.2} < 7.05");
    }
}

pub(super) fn assert_focused_chip(
    cx: &mut gpui::VisualTestContext,
    rest_bounds: gpui::Bounds<gpui::Pixels>,
    look: crate::g2::quick_look_overlay::Look,
    tag: &str,
    hovered: bool,
    pressed: bool,
) {
    cx.update(|window, _| {
        assert_chip_scene(window, rest_bounds, look, true, hovered, pressed, tag);
    });
}

fn theme_named(name: &str) -> crate::palette::Theme {
    let fixtures = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    crate::palette::Theme::from_text(
        fixtures
            .get("palettes")
            .unwrap()
            .get(name)
            .unwrap()
            .as_str()
            .unwrap(),
    )
}

pub(super) fn open_expanded_image_in_theme(
    cx: &mut TestAppContext,
    name: &str,
    svg: &Path,
) -> (
    gpui::Entity<crate::state::Shell>,
    gpui::VisualTestContext,
    crate::g2::quick_look_overlay::Look,
    gpui::Bounds<gpui::Pixels>,
) {
    let theme = theme_named(name);
    let (shell, mut cx, _requests, _script) = mounted(cx);
    cx.update(|_, cx| cx.set_global(theme));
    let look = cx.update(|window, _| {
        crate::g2::quick_look_overlay::Look::of_text(&window.text_style(), theme)
    });
    cx.simulate_resize(size(px(1200.), px(760.)));
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("alpha", true), file("photo.png", "image-png")],
        2,
    );
    open_revealed_image(&shell, &mut cx, svg, 1200., 760.);
    press(&mut cx, "e");
    draw(&mut cx);
    let rest_bounds = cx.debug_bounds("pv1-close").expect("rest close chip");
    (shell, cx, look, rest_bounds)
}

#[gpui::test]
fn expanded_image_close_chip_pairs_ink_across_focus_hover_and_press(cx: &mut TestAppContext) {
    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &svg_file.file);
        press(&mut cx, "tab");
        cx.simulate_mouse_move(gpui::point(px(20.), px(20.)), None, gpui::Modifiers::none());
        draw(&mut cx);
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/focus"),
            false,
            false,
        );
        cx.simulate_mouse_move(rest_bounds.center(), None, gpui::Modifiers::none());
        draw(&mut cx);
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/focus+hover"),
            true,
            false,
        );
        cx.simulate_mouse_down(
            rest_bounds.center(),
            gpui::MouseButton::Left,
            gpui::Modifiers::none(),
        );
        draw(&mut cx);
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/focus+press"),
            true,
            true,
        );
        close(&shell, &mut cx);
    }
}

pub(super) fn move_to(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
    draw(cx);
}

pub(super) fn quick_look_view(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &gpui::VisualTestContext,
) -> gpui::Entity<crate::g2::quick_look_overlay::QuickLook> {
    shell.read_with(cx, |shell, _| {
        shell.quick_look.as_ref().expect("open card").view.clone()
    })
}

pub(super) fn quick_look_hovered(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &gpui::VisualTestContext,
) -> Option<Hit> {
    quick_look_view(shell, cx).read_with(cx, |ql, _| ql.hovered())
}

pub(super) fn quick_look_close_hovered(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &gpui::VisualTestContext,
) -> bool {
    quick_look_view(shell, cx).read_with(cx, |ql, _| ql.observations.borrow().close_hovered)
}

fn set_name_bar(
    shell: &gpui::Entity<crate::state::Shell>,
    cx: &mut gpui::VisualTestContext,
    on: bool,
) {
    let data = flea::jsondoc::parse(&format!(
        r#"{{"preview":{{"nameBar":{}}}}}"#,
        if on { "true" } else { "false" }
    ))
    .unwrap();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.apply_settings(data.clone(), window, cx);
        });
    });
    draw(cx);
}

fn assert_rest_chip(
    cx: &mut gpui::VisualTestContext,
    rest_bounds: gpui::Bounds<gpui::Pixels>,
    look: crate::g2::quick_look_overlay::Look,
    tag: &str,
) {
    cx.update(|window, _| {
        assert_chip_scene(window, rest_bounds, look, false, false, false, tag);
    });
}

#[gpui::test]
fn expanded_image_close_chip_clears_hover_on_collapse_and_re_activates_on_fresh_hover(
    cx: &mut TestAppContext,
) {
    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    for name in ["tokyo-night", "catppuccin-latte"] {
        let (shell, mut cx, look, rest_bounds) =
            open_expanded_image_in_theme(cx, name, &svg_file.file);
        assert_rest_chip(&mut cx, rest_bounds, look, &format!("{name}/initial-rest"));

        // Hover the close chip, then collapse so it unmounts while hovered.
        move_to(&mut cx, rest_bounds.center());
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(quick_look_close_hovered(&shell, &cx));

        press(&mut cx, "e");
        draw(&mut cx);
        draw(&mut cx);
        assert!(cx.debug_bounds("pv1-close").is_none());
        assert_ne!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(!quick_look_close_hovered(&shell, &cx));

        // Move pointer away while unmounted, then re-expand without moving.
        move_to(&mut cx, gpui::point(px(600.), px(380.)));
        press(&mut cx, "e");
        draw(&mut cx);
        draw(&mut cx);
        assert_ne!(
            quick_look_hovered(&shell, &cx),
            Some(Hit::Close),
            "{name}: stale Hit::Close hover must clear after collapse unmount"
        );
        assert!(!quick_look_close_hovered(&shell, &cx));
        assert_rest_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/re-expand-rest"),
        );

        // Tab must select plain focus (secondary_focus[0]), not focus+hover (secondary_focus[1]).
        press(&mut cx, "tab");
        draw(&mut cx);
        assert_eq!(quick_look_focused(&shell, &mut cx), Some(Hit::Close));
        assert_eq!(quick_look_hovered(&shell, &cx), None);
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/re-expand-focus"),
            false,
            false,
        );

        // Fresh hover after remount still activates Hit::Close and focus+hover fill/ink.
        move_to(&mut cx, rest_bounds.center());
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(quick_look_close_hovered(&shell, &cx));
        assert_focused_chip(
            &mut cx,
            rest_bounds,
            look,
            &format!("{name}/re-expand-fresh-hover"),
            true,
            false,
        );

        // Parked pointer inside chip bounds during collapse and re-expand re-activates hover cleanly.
        press(&mut cx, "tab");
        draw(&mut cx);
        press(&mut cx, "e");
        draw(&mut cx);
        draw(&mut cx);
        assert_eq!(quick_look_hovered(&shell, &cx), None);
        press(&mut cx, "e");
        draw(&mut cx);
        draw(&mut cx);
        assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
        assert!(quick_look_close_hovered(&shell, &cx));

        close(&shell, &mut cx);
    }
}

#[gpui::test]
fn expanded_image_close_chip_clears_hover_on_name_bar_subject_switch(cx: &mut TestAppContext) {
    let svg_file =
        TempSvg::new(br#"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="400"/>"#);
    let (shell, mut cx, look, rest_bounds) =
        open_expanded_image_in_theme(cx, "tokyo-night", &svg_file.file);
    let center = gpui::point(px(600.), px(380.));

    // Path A: hover close chip, enable nameBar so floating chip unmounts, move away, disable nameBar.
    move_to(&mut cx, rest_bounds.center());
    assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    set_name_bar(&shell, &mut cx, true);
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_some());
    assert_ne!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    move_to(&mut cx, center);
    set_name_bar(&shell, &mut cx, false);
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_none());
    assert_ne!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    assert!(!quick_look_close_hovered(&shell, &cx));
    assert_rest_chip(&mut cx, rest_bounds, look, "namebar-return-rest");

    // Path B: hover close chip, switch subject body to Body::Link (name bar), move away, return to Body::Image.
    move_to(&mut cx, rest_bounds.center());
    assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    let view = quick_look_view(&shell, &cx);
    view.update(&mut cx, |ql, cx| {
        if let Some(subject) = ql.subject.as_mut() {
            subject.body = Body::Link {
                path: svg_file.file.clone(),
                w: 1200.,
                h: 760.,
                target: "photo.png".into(),
            };
        }
        cx.notify();
    });
    draw(&mut cx);
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_some());
    assert_ne!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    move_to(&mut cx, center);
    view.update(&mut cx, |ql, cx| {
        if let Some(subject) = ql.subject.as_mut() {
            subject.body = Body::Image {
                path: svg_file.file.clone(),
                w: 1200.,
                h: 760.,
            };
        }
        cx.notify();
    });
    draw(&mut cx);
    draw(&mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_none());
    assert_ne!(quick_look_hovered(&shell, &cx), Some(Hit::Close));
    assert!(!quick_look_close_hovered(&shell, &cx));
    assert_rest_chip(&mut cx, rest_bounds, look, "link-return-rest");

    // Unrelated hover target (Hit::OpenWith) is preserved when close chip is unmounted.
    view.update(&mut cx, |ql, cx| {
        ql.hovered = Some(Hit::OpenWith);
        ql.set_expanded(false, cx);
    });
    assert_eq!(quick_look_hovered(&shell, &cx), Some(Hit::OpenWith));

    close(&shell, &mut cx);
}
