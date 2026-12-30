//! Verification for the pointer-attached Copy/Move/Link drag indicator badge (#453).
use super::*;
use crate::g2::drag_drop::mounted_tests::{centre, frame, open, Root};
use crate::list::bench;
use flea::theme::ratio;
use gpui::{
    point, px, size, AppContext, Modifiers, ModifiersChangedEvent, MouseButton, VisualTestContext,
};

fn status_lines(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Shell>) -> Vec<String> {
    handle
        .update(vcx, |shell, _, cx| {
            shell.status_messages(cx, |messages, _| {
                messages
                    .activities()
                    .iter()
                    .map(|entry| entry.text.clone())
                    .collect()
            })
        })
        .unwrap()
}

fn has_badge_quad(vcx: &mut VisualTestContext, expected: BadgeColors) -> bool {
    let (quads, scale, at) = vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        (
            window.painted_quads(),
            window.scale_factor(),
            window.mouse_position(),
        )
    });
    let expected_x = (f32::from(at.x) + BADGE_OFFSET_X) * scale;
    let expected_y = (f32::from(at.y) + BADGE_OFFSET_Y) * scale;
    quads.iter().any(|quad| {
        (quad.bounds.origin.x.0 - expected_x).abs() <= scale
            && (quad.bounds.origin.y.0 - expected_y).abs() <= scale
            && quad.border_widths.top.0 > 0.
            && quad.border_color == expected.border
            && quad.background == expected.ground.into()
    })
}

#[test]
fn badge_colors_meet_wcag_aa_across_dark_light_ayu_and_glassy() {
    let themes = [
        (
            "dark",
            "background='#1a1b26'\nforeground='#c0caf5'\ndark_background='#16161e'\naccent='#7aa2f7'\n",
            false,
        ),
        (
            "light",
            "background='#eff1f5'\nforeground='#4c4f69'\ndark_background='#e6e9ef'\naccent='#1e66f5'\n",
            false,
        ),
        (
            "ayu-dark",
            "background='#0b0e14'\nforeground='#bfbdb6'\ndark_background='#0f131a'\naccent='#e6b450'\n",
            false,
        ),
        (
            "ayu-light",
            "background='#f8f9fa'\nforeground='#5c6166'\ndark_background='#f3f4f5'\naccent='#ff9940'\n",
            false,
        ),
        (
            "glassy",
            "background='#101315'\nforeground='#cacccc'\ndark_background='#181825'\naccent='#7aa2f7'\n",
            true,
        ),
    ];
    for (name, text, glassy) in themes {
        let mut theme = Theme::from_text(text);
        if glassy {
            theme.glass = crate::palette::GlassInputs::resolve(text, "", "", false, true);
        }
        for verb in [Verb::Copy, Verb::Move, Verb::Link] {
            let colors = BadgeColors::resolve(theme, verb);
            assert_eq!(
                colors.ground.a, 1.,
                "{name} {verb:?} pill surface is opaque"
            );
            let ground = color(colors.ground);
            let label_ratio = ratio(color(colors.label), ground);
            let glyph_ratio = ratio(color(colors.glyph), ground);
            let border_ratio = ratio(color(colors.border), ground);
            assert!(
                label_ratio >= 4.5,
                "{name} {verb:?} label contrast {label_ratio:.2}"
            );
            assert!(
                glyph_ratio >= 4.5,
                "{name} {verb:?} glyph contrast {glyph_ratio:.2}"
            );
            assert!(
                border_ratio >= 3.0,
                "{name} {verb:?} border contrast {border_ratio:.2}"
            );
        }
    }
}

#[test]
fn badge_placement_clears_flock_and_row_and_clamps_to_viewport() {
    let viewport = size(px(1100.), px(700.));
    let badge = size(px(64.), px(22.));
    let at = point(px(200.), px(150.));
    let placed = place_badge(at, badge, viewport);
    assert_eq!(placed.x, px(200. + BADGE_OFFSET_X));
    assert_eq!(placed.y, px(150. + BADGE_OFFSET_Y));
    assert!(
        f32::from(placed.y) >= f32::from(at.y) + carry::OFFSET.1 + carry::GLYPH,
        "badge sits below the flock marks and drop target row"
    );

    let bottom = place_badge(point(px(200.), px(670.)), badge, viewport);
    assert!(bottom.y + badge.height <= px(670. - ABOVE_POINTER_GAP + 0.1));
    assert!(bottom.y >= px(VIEWPORT_MARGIN));

    let right = place_badge(point(px(1070.), px(150.)), badge, viewport);
    assert!(right.x + badge.width <= viewport.width - px(VIEWPORT_MARGIN));
}

#[test]
fn badge_tracks_status_bar_verb_across_modifiers_and_targets() {
    let root = Root::new("badge-verbs");
    let mut cx = bench::real_cx();
    let (handle, _) = open(&mut cx, root.src());
    frame(&mut cx, handle);
    let folder = centre(&mut cx, handle, 0);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    let theme = vcx.update(|_, cx| cx.try_global::<Theme>().copied().unwrap_or_default());

    assert_eq!(
        handle
            .update(&mut vcx, |shell, window, cx| shell
                .file_drag_verb(window, cx))
            .unwrap(),
        None,
        "no badge at idle"
    );

    vcx.simulate_mouse_down(file, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(
        point(file.x + px(12.), file.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    for _ in 0..2 {
        vcx.simulate_mouse_move(folder, Some(MouseButton::Left), Modifiers::none());
        vcx.run_until_parked();
    }

    let check = |vcx: &mut VisualTestContext, verb: Verb, prefix: &str| {
        let got = handle
            .update(vcx, |shell, window, cx| shell.file_drag_verb(window, cx))
            .unwrap();
        assert_eq!(got, Some(verb));
        let lines = status_lines(vcx, handle);
        assert!(
            lines.iter().any(|line| line.starts_with(prefix)),
            "expected status line starting with {prefix:?}, got {lines:?}"
        );
        assert!(
            has_badge_quad(vcx, BadgeColors::resolve(theme, verb)),
            "expected painted pill quad for {verb:?}"
        );
    };

    check(&mut vcx, Verb::Move, "Move 1 item to alpha");

    let send_mods = |vcx: &mut VisualTestContext, modifiers: Modifiers| {
        vcx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                    modifiers,
                    capslock: Default::default(),
                }),
                cx,
            );
        });
        vcx.run_until_parked();
    };

    let ctrl = Modifiers {
        control: true,
        ..Modifiers::none()
    };
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::none()
    };

    send_mods(&mut vcx, ctrl);
    check(&mut vcx, Verb::Copy, "Copy 1 item to alpha");

    send_mods(&mut vcx, ctrl_shift);
    check(&mut vcx, Verb::Link, "Link 1 item to alpha");

    send_mods(&mut vcx, shift);
    check(&mut vcx, Verb::Move, "Move 1 item to alpha");

    // Moving off the folder row onto the carried row falls back to held drag wording and updates live with Ctrl.
    send_mods(&mut vcx, Modifiers::none());
    for _ in 0..2 {
        vcx.simulate_mouse_move(file, Some(MouseButton::Left), Modifiers::none());
        vcx.run_until_parked();
    }
    check(&mut vcx, Verb::Move, "Move 1 item to a folder");

    send_mods(&mut vcx, ctrl);
    check(&mut vcx, Verb::Copy, "Copy 1 item to a folder");

    // Cancelling the drag clears both the resolved verb and the painted pill.
    handle
        .update(&mut vcx, |shell, window, cx| {
            assert!(shell.escape_file_drag(window, cx));
            assert_eq!(shell.file_drag_verb(window, cx), None);
        })
        .unwrap();
    assert!(!has_badge_quad(
        &mut vcx,
        BadgeColors::resolve(theme, Verb::Copy)
    ));
}

#[test]
fn badge_paints_during_native_platform_drag_and_uses_localized_labels() {
    let root = Root::new("badge-native");
    let mut cx = bench::real_cx();
    let (handle, _) = open(&mut cx, root.src());
    handle
        .update(&mut cx, |shell, window, cx| {
            shell.follow_file_drags(window, cx);
            assert_eq!(verb_label(&shell.locale.catalog, Verb::Copy), "Copy");
            assert_eq!(verb_label(&shell.locale.catalog, Verb::Move), "Move");
            assert_eq!(verb_label(&shell.locale.catalog, Verb::Link), "Link");
        })
        .unwrap();
    frame(&mut cx, handle);
    let file = centre(&mut cx, handle, 1);
    let folder = centre(&mut cx, handle, 0);
    cx.platform()
        .window(handle.into())
        .unwrap()
        .set_start_external_drag_result(true);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    let theme = vcx.update(|_, cx| cx.try_global::<Theme>().copied().unwrap_or_default());

    vcx.simulate_mouse_move(file, None, Modifiers::none());
    vcx.simulate_mouse_down(file, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(
        point(file.x + px(12.), file.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.simulate_mouse_move(folder, Some(MouseButton::Left), Modifiers::none());
        vcx.run_until_parked();
    }
    assert!(
        has_badge_quad(&mut vcx, BadgeColors::resolve(theme, Verb::Move)),
        "badge still paints inside the window when the platform draws the native drag image"
    );
    for verb in [Verb::Copy, Verb::Move, Verb::Link] {
        let (key, bytes) = verb_svg(verb);
        assert!(key.starts_with("flea-drag:"));
        assert!(std::str::from_utf8(bytes).unwrap().contains("<svg"));
    }
    vcx.simulate_mouse_up(folder, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();
    assert_eq!(
        handle
            .update(&mut vcx, |shell, window, cx| shell
                .file_drag_verb(window, cx))
            .unwrap(),
        None
    );
}

#[test]
fn badge_matches_cross_device_facts_and_ignores_non_file_drags() {
    let root = Root::new("badge-xdev");
    let mut cx = bench::real_cx();
    let (handle, _) = open(&mut cx, root.src());
    frame(&mut cx, handle);
    let folder = centre(&mut cx, handle, 0);
    let file = centre(&mut cx, handle, 1);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);

    vcx.simulate_mouse_down(file, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(
        point(file.x + px(12.), file.y),
        Some(MouseButton::Left),
        Modifiers::none(),
    );
    for _ in 0..2 {
        vcx.simulate_mouse_move(folder, Some(MouseButton::Left), Modifiers::none());
        vcx.run_until_parked();
    }
    handle
        .update(&mut vcx, |shell, window, cx| {
            let cue = &mut cx.global_mut::<Drags>().cue.as_mut().unwrap().1;
            cue.set_test_facts(Facts {
                src_dev: 1,
                dest_dev: 2,
                deletable: true,
                refused: None,
            });
            shell.refresh_file_cue(window, cx);
            assert_eq!(shell.file_drag_verb(window, cx), Some(Verb::Copy));
            assert!(shell.escape_file_drag(window, cx));
        })
        .unwrap();

    // A non-file GPUI drag (such as a tab drag) carries no file lift or cue and renders no badge.
    handle
        .update(&mut vcx, |shell, window, cx| {
            let view = cx.new(|_| gpui::Empty);
            cx.start_drag((), view, point(px(0.), px(0.)), None);
            assert!(cx.has_active_drag());
            assert_eq!(shell.file_drag_verb(window, cx), None);
            cx.stop_active_drag(window);
        })
        .unwrap();
}
