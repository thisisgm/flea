use super::{host::OutputView, model::Action, tests::selected};
use flea::ui_logic_print_convert::output::Kind;
use gpui::TestAppContext;
use std::sync::Arc;

#[gpui::test]
fn op4_real_entity_draws_convert_anatomy_and_native_keys(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(crate::list::Typeface::omarchy_default()));
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let theme = crate::palette::Theme::default();
        let p = crate::list::Palette::inherited(&window.text_style(), theme);
        let palette = crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.);
        OutputView::new(Arc::new(crate::test_catalogs::english()), palette, cx)
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        assert!(view.open(
            Action::Convert,
            selected(Kind::Image, &["photo.png"]),
            window,
            cx
        ));
    });
    vcx.run_until_parked_with_frame();
    let frame = vcx.debug_bounds("op4-card").unwrap();
    let title = vcx.debug_bounds("op4-title").unwrap();
    let rule = vcx.debug_bounds("op4-rule").unwrap();
    assert_eq!(f32::from(frame.size.width), 394.);
    let body = vcx.debug_bounds("op4-body").unwrap();
    let buttons = vcx.debug_bounds("op4-buttons").unwrap();
    eprintln!(
        "OP4_GEOMETRY card={} body={} title={} rule={} buttons={}",
        f32::from(frame.size.height),
        f32::from(body.size.height),
        f32::from(title.size.height),
        f32::from(rule.size.height),
        f32::from(buttons.size.height)
    );
    assert!(
        (f32::from(frame.size.height) - 510.5).abs() < 1.,
        "card height {}",
        f32::from(frame.size.height)
    );
    assert_eq!(f32::from(title.origin.x - frame.origin.x), 17.);
    assert_eq!(f32::from(rule.size.width), 392.);
    assert!((f32::from(frame.origin.y + frame.size.height / 2.) - 350.).abs() < 1.);
    vcx.simulate_keystrokes("tab space");
    assert!(view.read_with(
        &vcx,
        |v, _| matches!(&v.model.card, Some(super::model::Card::Convert(c)) if c.strip)
    ));
    vcx.simulate_keystrokes("escape");
    assert!(view.read_with(&vcx, |v, _| v.model.card.is_none()));
}

#[gpui::test]
fn op4_print_and_combine_have_expected_width_and_preview_height(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(crate::list::Typeface::omarchy_default()));
    for action in [Action::Print, Action::Combine] {
        let (view, mut vcx) = cx.add_window_view(|window, cx| {
            window.activate_window();
            let p = crate::list::Palette::inherited(
                &window.text_style(),
                crate::palette::Theme::default(),
            );
            OutputView::new(
                Arc::new(crate::test_catalogs::english()),
                crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
                cx,
            )
        });
        vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
        view.update_in(&mut vcx, |view, window, cx| {
            view.open(
                action,
                selected(Kind::Image, &["a.png", "b.jpg"]),
                window,
                cx,
            );
        });
        vcx.run_until_parked_with_frame();
        assert_eq!(
            f32::from(vcx.debug_bounds("op4-card").unwrap().size.width),
            552.
        );
        if action == Action::Combine {
            assert_eq!(
                f32::from(vcx.debug_bounds("op4-preview").unwrap().size.height),
                280.
            );
            assert_eq!(
                vcx.debug_bounds("op4-columns").unwrap().origin.x,
                vcx.debug_bounds("op4-background").unwrap().origin.x
            );
        }
    }
}

#[gpui::test]
fn op4_held_images_land_atomically_and_pointer_keys_reorder_the_real_preview(
    cx: &mut TestAppContext,
) {
    let (view, mut vcx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p =
            crate::list::Palette::inherited(&window.text_style(), crate::palette::Theme::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    vcx.simulate_resize(gpui::size(gpui::px(1100.), gpui::px(700.)));
    view.update_in(&mut vcx, |view, window, cx| {
        view.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.jpg"]),
            window,
            cx,
        );
        let image = Arc::new(crate::image_frame::still(
            image::RgbaImage::from_raw(1, 1, vec![255; 4]).unwrap(),
        ));
        let thumbs = ["a.png", "b.jpg"]
            .iter()
            .map(|name| super::seam::Thumbnail {
                path: format!("/fixture/{name}"),
                size: (100, 100),
                image: image.clone(),
            })
            .collect::<Vec<_>>();
        assert!(!view.set_thumbnails(10, thumbs.clone(), cx));
        assert!(view.set_thumbnails(11, thumbs.clone(), cx));
        assert!(!view.set_thumbnails(11, thumbs[..1].to_vec(), cx));
        assert_eq!(view.thumbnails.len(), 2);
    });
    vcx.run_until_parked_with_frame();
    let bounds = view.read_with(&vcx, |v, _| v.preview.borrow().bounds);
    let left = bounds.origin + gpui::point(bounds.size.width / 4., bounds.size.height / 2.);
    let right = bounds.origin + gpui::point(bounds.size.width * 3. / 4., bounds.size.height / 2.);
    vcx.simulate_mouse_down(left, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_move(
        right,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    vcx.simulate_mouse_up(right, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.run_until_parked();
    assert!(
        view.read_with(&vcx, |v, _| v.model.selection.as_ref().unwrap().files[0]
            .path
            .ends_with("b.jpg"))
    );
    vcx.simulate_keystrokes("[");
    assert!(
        view.read_with(&vcx, |v, _| v.model.selection.as_ref().unwrap().files[0]
            .path
            .ends_with("a.png"))
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(view.read_with(&vcx, |v, _| v.thumbnails.is_empty()));
}

#[gpui::test]
fn output_cards_follow_the_live_face_and_keep_hairlines_and_preview(cx: &mut TestAppContext) {
    use gpui::{px, size};

    for action in [Action::Convert, Action::Print, Action::Combine] {
        let (view, mut cx) = cx.add_window_view(|window, cx| {
            window.activate_window();
            let p = crate::list::Palette::inherited(&window.text_style(), Default::default());
            OutputView::new(
                Arc::new(crate::test_catalogs::english()),
                crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
                cx,
            )
        });
        cx.simulate_resize(size(px(1100.), px(700.)));
        view.update_in(&mut cx, |view, window, cx| {
            assert!(view.open(
                action,
                selected(Kind::Image, &["a.png", "b.jpg"]),
                window,
                cx
            ));
        });
        for (base, caption, convert, print, combine, button, row) in [
            (10, 8., 281., 394., 394., 24., 26.),
            (14, 12., 394., 552., 552., 30., 37.),
            (20, 17., 563., 789., 789., 43., 53.),
        ] {
            cx.update(|window, cx| {
                cx.set_global(crate::list::Typeface::omarchy_default().at_base(base));
                window.refresh();
                window.draw(cx);
            });
            let scale = view.read_with(&cx, |view, _| view.scale);
            assert_eq!((scale.body, scale.caption), (base as f32, caption));
            let card = cx.debug_bounds("op4-card").unwrap();
            assert_eq!(
                card.size.width,
                px(match action {
                    Action::Convert => convert,
                    Action::Print => print,
                    Action::Combine => combine,
                })
            );
            assert!(card.top() >= px(0.) && card.bottom() <= px(700.));
            let mut height = |id| cx.debug_bounds(id).unwrap().size.height;
            assert_eq!(height("op4-rule"), px(1.));
            assert_eq!(height("op4-control-Submit"), px(button));
            match action {
                Action::Print => assert_eq!(height("op4-printer"), px(button)),
                Action::Convert => assert_eq!(height("review-op4-format-0"), px(row)),
                Action::Combine if base < 20 => assert_eq!(height("op4-preview"), px(280.)),
                Action::Combine => {
                    let preview = cx.debug_bounds("op4-preview").unwrap();
                    let body = cx.debug_bounds("op4-body").unwrap();
                    let name = cx.debug_bounds("op4-control-Field(Name)").unwrap();
                    assert!(preview.size.height >= scale.px(112.));
                    assert!(preview.size.height < px(280.));
                    assert!(preview.top() >= body.top() && name.bottom() <= body.bottom());
                }
            }
        }
    }
}

#[gpui::test]
fn combine_handles_large_inherited_font_without_panicking(cx: &mut TestAppContext) {
    use gpui::{px, size};
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let p = crate::list::Palette::inherited(&window.text_style(), Default::default());
        OutputView::new(
            Arc::new(crate::test_catalogs::english()),
            crate::g2::file_ops::palette::CardPalette::from_list(&p, 8.),
            cx,
        )
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    view.update_in(&mut cx, |view, window, cx| {
        assert!(view.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.jpg"]),
            window,
            cx
        ));
    });
    for base in [36, 40] {
        cx.update(|window, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(base));
            window.refresh();
            window.draw(cx);
        });
        let preview = cx.debug_bounds("op4-preview").unwrap();
        assert_eq!(preview.size.height, px(280.));
    }
}
