use super::{
    controls::Control,
    host::OutputView,
    model::{Action, Card, Focus},
    tests::selected,
};
use flea::ui_logic_print_convert::output::{Kind, COMBINE_FORMATS};
use gpui::{div, prelude::*, px, size, Context, Entity, SharedString, Window};
use std::sync::Arc;

struct Dialog {
    output: Entity<OutputView>,
    font: SharedString,
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .font_family(self.font.clone())
            .child(self.output.clone())
    }
}

#[test]
fn combine_options_fit_at_all_sizes_and_both_radii() {
    let mut cx = crate::list::bench::real_cx();
    let catalog = Arc::new(crate::test_catalogs::english());
    for (base, radius) in (9..=20).flat_map(|base| [0., 8.].map(|radius| (base, radius))) {
        check_combine_layout(&mut cx, catalog.clone(), base, radius, &[1260., 560.]);
    }
}

#[test]
fn combine_options_fit_in_every_catalog_at_narrow_width() {
    let mut cx = crate::list::bench::real_cx();
    let roster = crate::row::fit_tests::catalog("en");
    assert!(roster.roster().len() >= 50);
    for locale in roster.roster() {
        let mut catalog = crate::row::fit_tests::catalog(&locale.code);
        assert_eq!(catalog.language(), locale.code);
        Arc::make_mut(&mut catalog).mark_paragraphs();
        check_combine_layout(&mut cx, catalog, 20, 8., &[560.]);
    }
}

fn check_combine_layout(
    cx: &mut gpui::TestAppContext,
    catalog: Arc<flea::i18n::I18n>,
    base: u32,
    radius: f32,
    widths: &[f32],
) {
    let face = crate::list::bench::bench_typeface().at_base(base);
    cx.update(|cx| cx.set_global(face.clone()));
    let (dialog, vcx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_scale_factor(1.);
        window.set_layout_mirrored(catalog.locale().right_to_left);
        let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
            &window.text_style(),
            Default::default(),
            radius,
        );
        Dialog {
            output: cx.new(|cx| OutputView::new(catalog, palette, cx)),
            font: face.font.family.clone(),
        }
    });
    vcx.simulate_resize(size(px(1260.), px(754.)));
    let output = dialog.read_with(vcx, |dialog, _| dialog.output.clone());
    output.update_in(vcx, |view, window, cx| {
        assert!(view.open(
            Action::Combine,
            selected(Kind::Image, &["a.png", "b.png"]),
            window,
            cx,
        ));
    });
    vcx.run_until_parked();
    for &width in widths {
        vcx.simulate_resize(size(px(width), px(1000.)));
        for &format in COMBINE_FORMATS {
            output.update(vcx, |view, cx| {
                let Some(Card::Combine(combine)) = &mut view.model.card else {
                    unreachable!()
                };
                combine.format = format.into();
                cx.notify();
            });
            vcx.run_until_parked();
            assert_combine_options(&output, vcx, &face, format);
        }
    }
    vcx.update(|window, _| window.remove_window());
}

fn assert_combine_options(
    output: &Entity<OutputView>,
    vcx: &mut gpui::VisualTestContext,
    face: &crate::list::Typeface,
    format: &str,
) {
    let card = vcx.debug_bounds("op4-card").unwrap();
    let wells = [
        (Focus::Layout, "op4-well-Layout"),
        (Focus::Spacing, "op4-well-Spacing"),
        (Focus::Format, "op4-well-Format"),
        (Focus::Background, "op4-well-Background"),
    ]
    .map(|(focus, selector)| (focus, vcx.debug_bounds(selector).unwrap()));
    output.update_in(vcx, |view, window, _| {
        let backgrounds: &[&str] = if format == "jpg" {
            &["White", "Black"]
        } else {
            &["Transparent", "White", "Black"]
        };

        for (focus, keys) in [
            (Focus::Layout, &["Row", "Column", "Grid"][..]),
            (Focus::Spacing, &["None", "Small", "Large"][..]),
            (Focus::Format, COMBINE_FORMATS),
            (Focus::Background, backgrounds),
        ] {
            let mut bounds = Vec::new();
            for (i, key) in keys.iter().enumerate() {
                let code = Control::Choice(focus, i).code();
                let option = view
                    .observed
                    .probe
                    .bounds(&format!("control:{code}"))
                    .unwrap();
                let label = view.catalog.tr(&format!("dialogs.output.choice.{key}"));
                crate::controls::assert_option_fits(window, face, card, option, &label);
                let clip = view
                    .observed
                    .probe
                    .bounds(&format!("control:{code}:mask"))
                    .unwrap();
                assert!(
                    clip.left() <= option.left() && option.right() <= clip.right(),
                    "{label} escapes its text clip"
                );
                assert!(
                    bounds.iter().all(|sibling| !option.intersects(sibling)),
                    "{label} overlaps another option"
                );
                bounds.push(option);
            }
            if let Some((_, well)) = wells.iter().find(|(group, _)| *group == focus)
                && bounds.iter().all(|option| option.top() == bounds[0].top())
            {
                let left = bounds
                    .iter()
                    .map(|option| option.left())
                    .reduce(gpui::Pixels::min)
                    .unwrap();
                let right = bounds
                    .iter()
                    .map(|option| option.right())
                    .reduce(gpui::Pixels::max)
                    .unwrap();
                let inset = px(view.scale.segments().inset);
                assert!(
                    (f32::from(left - well.left() - inset)).abs() < 1.,
                    "{focus:?}: left inset"
                );
                assert!(
                    (f32::from(well.right() - right - inset)).abs() < 1.,
                    "{focus:?}: right inset"
                );
            }
        }
    });
}

#[gpui::test]
fn convert_draws_one_selected_menu_row_and_a_single_focus_rail(cx: &mut gpui::TestAppContext) {
    let (view, vcx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_scale_factor(1.);
        let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
            &window.text_style(),
            Default::default(),
            0.,
        );
        OutputView::new(Arc::new(crate::test_catalogs::english()), palette, cx)
    });
    vcx.simulate_resize(size(px(1100.), px(800.)));
    view.update_in(vcx, |view, window, cx| {
        assert!(view.open(
            Action::Convert,
            selected(Kind::Image, &["a.png"]),
            window,
            cx
        ));
    });
    let draw = |vcx: &mut gpui::VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.painted_quads()
        })
    };
    let quads = draw(vcx);
    let (selected, colors) = view.read_with(vcx, |view, _| {
        let Some(super::model::Card::Convert(card)) = &view.model.card else {
            panic!("Convert closed")
        };
        let control = Control::Choice(Focus::Formats, card.cursor).code();
        (
            view.observed
                .probe
                .bounds(&format!("control:{control}"))
                .unwrap(),
            view.palette.controls,
        )
    });
    let list = vcx.debug_bounds("review-op4-format-0").unwrap();
    assert_eq!(selected.size, list.size);
    let wash = crate::controls::row_wash(colors, true, false);
    let scale = vcx.update(|window, _| window.scale_factor());
    let selected = selected.scale(scale);
    let list = list.scale(scale);
    let last = vcx
        .debug_bounds("review-op4-format-7")
        .unwrap()
        .scale(scale);
    let matches_selected = |quad: &gpui::Quad| {
        (quad.bounds.left().0 - selected.left().0).abs() <= 1.
            && (quad.bounds.top().0 - selected.top().0).abs() <= 1.
            && (quad.bounds.size.height.0 - selected.size.height.0).abs() <= 1.
    };
    let selection = quads
        .iter()
        .filter(|quad| quad.background.as_solid() == Some(wash))
        .map(|quad| quad.bounds)
        .collect::<Vec<_>>();
    assert!(
        quads.iter().any(|quad| {
            matches_selected(quad)
                && (quad.bounds.size.width.0 - selected.size.width.0).abs() <= 1.
                && quad.background.as_solid() == Some(wash)
        }),
        "selected row {selected:?}, wash painted at {selection:?}"
    );
    let rails = |quads: &[gpui::Quad]| {
        quads
            .iter()
            .filter(|quad| {
                quad.bounds.size.width.0 == 2. * scale
                    && (quad.bounds.left().0 - list.left().0).abs() <= 1.
                    && quad.bounds.top().0 >= list.top().0 - 1.
                    && quad.bounds.bottom().0 <= last.bottom().0 + 1.
                    && quad.background.as_solid() == Some(colors.focus)
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    let focused = rails(&quads);
    assert_eq!(focused.len(), 1, "one leading rail: {focused:?}");
    assert!(
        matches_selected(&focused[0]),
        "rail does not match {selected:?}: {focused:?}"
    );
    vcx.simulate_keystrokes("tab");
    let quads = draw(vcx);
    assert_eq!(
        view.read_with(vcx, |view, _| view.model.focus),
        Some(Focus::Check)
    );
    assert!(rails(&quads).is_empty());
}

#[test]
fn combine_field_ink_is_centered_and_keeps_its_baseline_on_focus() {
    use gpui::{AppContext, HeadlessAppContext, TextRenderingMode};
    use std::borrow::Cow;

    let mut app = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let face = crate::list::bench::bench_typeface().at_base(14);
    app.update(|cx| {
        cx.set_global(face.clone());
        cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    let handle = app
        .open_window(size(px(1100.), px(800.)), |window, cx| {
            window.set_scale_factor(1.);
            window.set_rem_size(px(14.));
            let theme = crate::palette::Theme::default();
            let palette = crate::g2::file_ops::palette::CardPalette::from_theme(
                &window.text_style(),
                theme,
                5.,
            );
            cx.new(|cx| Dialog {
                output: cx.new(|cx| {
                    OutputView::new(Arc::new(crate::test_catalogs::english()), palette, cx)
                }),
                font: face.font.family.clone(),
            })
        })
        .unwrap();
    let output = handle
        .update(&mut app, |dialog, window, cx| {
            let output = dialog.output.clone();
            output.update(cx, |view, cx| {
                assert!(view.open(
                    Action::Combine,
                    selected(Kind::Image, &["2.png", "b.png"]),
                    window,
                    cx,
                ));
                view.activate(Control::Choice(Focus::Layout, 2), window, cx);
            });
            output
        })
        .unwrap();

    for focus in [Focus::Columns, Focus::Name] {
        let mut measure = |target| {
            let bounds = app
                .update_window(handle.into(), |_, window, cx| {
                    output.update(cx, |view, cx| {
                        view.activate(Control::Field(target), window, cx);
                        if target == focus {
                            assert_eq!(view.editor.owner, Some(focus));
                            assert!(view.editor.entry.text.starts_with('2'));
                            view.editor.entry.move_to(0);
                        }
                    });
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let code = Control::Field(focus).code();
                    output
                        .read(cx)
                        .observed
                        .probe
                        .bounds(&format!("control:{code}"))
                        .unwrap()
                })
                .unwrap();
            let image = app.capture_screenshot(handle.into()).unwrap();
            let left = f32::from(bounds.left()).round() as u32;
            let top = f32::from(bounds.top()).round() as u32;
            let bottom = f32::from(bounds.bottom()).round() as u32;
            let paper = image.get_pixel(left + 20, top + 4);
            // The first digit is wider than the caret and precedes the extension or other text.
            let rows = (top + 4..bottom - 4)
                .filter(|&y| {
                    (left + 11..left + 18).any(|x| {
                        image.get_pixel(x, y).0[..3]
                            .iter()
                            .zip(&paper.0[..3])
                            .any(|(ink, paper)| ink.abs_diff(*paper) >= 40)
                    })
                })
                .collect::<Vec<_>>();
            (
                rows.first().unwrap() - top,
                bottom - rows.last().unwrap() - 1,
            )
        };
        let idle = measure(Focus::Layout);
        let active = measure(focus);
        assert_eq!(idle, active, "{focus:?} ink moves when focus changes");
        assert!(idle.0.abs_diff(idle.1) <= 1, "{focus:?}: {idle:?}");
    }
}
