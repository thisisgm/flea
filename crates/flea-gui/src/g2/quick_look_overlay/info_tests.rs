use super::super::{Body, QuickLook, Subject};
use flea::{
    jsondoc,
    ui_logic_preview_core::{kinds::State, quick_info::Info, rect::Shape},
};
use gpui::{
    px, size, AppContext, Entity, Modifiers, MouseButton, RenderImage, TestAppContext,
    VisualTestContext,
};
use std::sync::Arc;

fn picture(look: &Entity<QuickLook>, cx: &mut VisualTestContext, w: u32, h: u32) {
    let (width, height) = (f64::from(w), f64::from(h));
    look.update(cx, |look, cx| {
        look.manual_raster = true;
        look.open(
            Subject {
                name: "Sample.png".into(),
                hidden: false,
                icon: "image-png".into(),
                mode: 0o100644,
                state: State::Image,
                shape: Shape {
                    kind: State::Image,
                    known: true,
                    w: width,
                    h: height,
                    orient: 1,
                },
                body: Body::Image {
                    path: "/info/sample.png".into(),
                    w: width,
                    h: height,
                },
            },
            true,
            cx,
        );
        look.set_info_facts(Some(Info {
            size: 246,
            modified: 1_700_000_000,
            kind: "PNG image".into(),
        }));
    });
    draw(cx);
    look.update(cx, |look, cx| {
        let image = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(w, h))]);
        let profile = super::super::backdrop::analyze(&image);
        look.land_raster(Arc::new(image), profile, true, None, cx);
    });
    draw(cx);
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn toggle(look: &Entity<QuickLook>, cx: &mut VisualTestContext) {
    look.update(cx, |look, cx| {
        look.action("quickLookInfo", cx);
    });
    draw(cx);
}

fn check_picture(look: &Entity<QuickLook>, cx: &mut VisualTestContext, w: u32, h: u32) {
    let card = cx.debug_bounds("pv1-card").expect("picture card");
    let bar = cx.debug_bounds("pv1-bar").expect("picture name bar");
    let info = cx
        .debug_bounds("pv1-info")
        .expect("info on a tight picture");
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(info.top() >= bar.bottom());
    assert!(
        info.left() >= px(0.) && info.right() <= viewport.width && info.bottom() < viewport.height
    );
    assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
    check_picture_facts(cx, w, h);
    toggle(look, cx);
    assert!(cx.debug_bounds("pv1-info").is_none());
    assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
}

fn check_picture_facts(cx: &mut VisualTestContext, w: u32, h: u32) {
    let a11y = cx.update(|window, _| window.debug_a11y_tree_json().expect("accessible facts"));
    let (w, h) = (separated(w), separated(h));
    for fact in ["Size: 246 B", "Modified: ", &format!("Pixels: {w} × {h}")] {
        assert!(a11y.contains(fact), "{a11y}");
    }
}

fn separated(number: u32) -> String {
    if number < 1000 {
        number.to_string()
    } else {
        format!("{},{:03}", number / 1000, number % 1000)
    }
}

fn layout_cases(cx: &mut TestAppContext, image: (u32, u32)) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_accessibility_activation();
    cx.simulate_scale_factor_change(2.);
    let settings = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).expect("name bar");
    for (w, h, text) in [(1280., 800., 14), (560., 720., 20)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(text));
        });
        look.update(cx, |look, cx| look.apply_preview_settings(&settings, cx));
        picture(&look, cx, 900, 660);
        toggle(&look, cx);
        assert!(
            cx.debug_bounds("pv1-info").is_some(),
            "large picture control"
        );
        picture(&look, cx, image.0, image.1);
        check_picture(&look, cx, image.0, image.1);
    }
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round2_tight_small_image_info_follows_the_raster(cx: &mut TestAppContext) {
    layout_cases(cx, (64, 64));
}

#[gpui::test]
fn round2_tight_wide_image_info_follows_the_raster(cx: &mut TestAppContext) {
    layout_cases(cx, (2400, 300));
}

#[gpui::test]
fn round2_expanded_barless_info_eats_ground_clicks_with_chip_clearance(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_resize(size(px(1280.), px(800.)));
    picture(&look, cx, 300, 660);
    look.update(cx, |look, cx| look.set_expanded(true, cx));
    picture(&look, cx, 300, 660);
    toggle(&look, cx);
    let chip = cx.debug_bounds("pv1-close").expect("floating close chip");
    let info = cx
        .debug_bounds("pv1-info")
        .expect("info in the empty ground");
    cx.simulate_mouse_down(info.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(info.center(), MouseButton::Left, Modifiers::none());
    draw(cx);
    assert!(
        look.read_with(cx, |look, _| look.is_open()),
        "clicking the info panel closed Quick Look"
    );
    assert!(
        info.top() >= chip.bottom() + px(10.),
        "close chip needs a full inset of clearance"
    );
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round2_office_info_keeps_the_conversion_cap_and_ignores_unready_pages(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::{csv, office::OfficeView, Metrics, Palette};
    use flea::ui_logic_doc_preview::office::{Group, State as OfficeState};

    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let (office, subject) = cx.update(|_, cx| {
        let theme = crate::palette::Theme::default();
        let office = crate::g2::doc_preview::render::without_threads(|| {
            cx.new(|cx| {
                OfficeView::new(
                    true,
                    Palette {
                        background: theme.background,
                    },
                    Metrics {
                        gap: 9.,
                        margin: 28.,
                        row_height: 28.,
                    },
                    csv::TableFace {
                        font: gpui::font("JetBrains Mono"),
                        caption: px(12.),
                        line: 16.,
                        row_padding_x: 14.,
                        hairline: 1.,
                    },
                    csv::TablePalette {
                        foreground: theme.foreground,
                        bright: theme.foreground,
                        muted: theme.muted,
                    },
                    cx,
                )
            })
        });
        let subject = Subject {
            name: "Report.docx".into(),
            hidden: false,
            icon: "x-office-document".into(),
            mode: 0o100644,
            state: State::Pdf,
            shape: Shape::unknown(State::Pdf),
            body: Body::Doc(super::super::doc::Doc {
                view: super::super::doc::View::Office(office.clone()),
                path: "/info/Report.docx".into(),
                page: 0,
            }),
        };
        (office, subject)
    });
    office.update(cx, |office, cx| {
        office.office.state = OfficeState::Ready;
        office.office.group = Some(Group::Document);
        office.pdf.update(cx, |pdf, _| {
            pdf.first = Some(30);
            pdf.surface.sizes = vec![(600., 800.); 30];
        });
    });
    let detail =
        |cx: &mut VisualTestContext| look.read_with(cx, |look, cx| look.info_detail(&subject, cx));
    assert_eq!(detail(cx), Some(("preview.fact.pages", "30+".into())));
    office.update(cx, |office, cx| {
        office
            .pdf
            .update(cx, |pdf, _| pdf.surface.sizes.truncate(2));
    });
    assert_eq!(detail(cx), Some(("preview.fact.pages", "2".into())));
    office.update(cx, |office, _| {
        office.office.state = OfficeState::Converting
    });
    assert_eq!(detail(cx), None);
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round2_panel_paints_an_elevated_contrast_border_in_stock_and_tinted_themes(
    cx: &mut TestAppContext,
) {
    use flea::theme::ratio;

    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    for tokens in [
        "background = \"#101315\"\nforeground = \"#d4d7da\"",
        "background = \"#f5f6f9\"\nforeground = \"#1e2229\"",
        include_str!("../../../../../tests/fixtures/sunset/colors.toml"),
        include_str!("../../../../../tests/fixtures/cool-dawn/colors.toml"),
    ] {
        cx.update(|_, cx| cx.set_global(crate::palette::Theme::from_text(tokens)));
        picture(&look, cx, 900, 660);
        toggle(&look, cx);
        let bounds = cx.debug_bounds("pv1-info").expect("info panel");
        let (surface, ground, border) = cx.update(|window, cx| {
            let place = bounds.scale(window.scale_factor());
            let quads = window.painted_quads();
            let ground = quads
                .iter()
                .filter(|quad| quad.bounds == place)
                .find_map(|quad| quad.background.as_solid().filter(|ink| ink.a == 1.))
                .expect("opaque info fill");
            let border = quads
                .iter()
                .find(|quad| quad.bounds == place && quad.border_widths.top.0 > 0.)
                .expect("info border repaints")
                .border_color;
            (
                look.read(cx).window_look(window, cx).surface,
                ground,
                border,
            )
        });
        assert_ne!(
            crate::palette::color(ground),
            crate::palette::color(surface)
        );
        assert_eq!(border.a, 1.);
        assert!(
            ratio(crate::palette::color(ground), crate::palette::color(border)) >= 3.,
            "the info border clears 3:1 on {tokens:?}: {border:?} on {ground:?}"
        );
        toggle(&look, cx);
    }
    cx.update(|window, _| window.remove_window());
}

fn round3_picture_layout(cx: &mut TestAppContext, image: (u32, u32), inside_at_default: bool) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_scale_factor_change(2.);
    let settings = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).expect("name bar");
    for (w, h, text, inside) in [
        (1280., 800., 14, inside_at_default),
        (560., 720., 20, false),
    ] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(text));
        });
        look.update(cx, |look, cx| look.apply_preview_settings(&settings, cx));
        picture(&look, cx, image.0, image.1);
        toggle(&look, cx);
        let card = cx.debug_bounds("pv1-card").expect("picture card");
        let info = cx.debug_bounds("pv1-info").expect("picture info");
        let inset = look.read_with(cx, |look, _| look.scale.px(10.));
        let label = format!("{image:?} at {w}x{h} text {text}: {info:?}, {card:?}");
        if inside {
            assert!(info.bottom() < card.bottom(), "{label}");
            assert_eq!(info.left() - card.left(), inset, "{label}");
            assert_eq!(card.right() - info.right(), inset, "{label}");
        } else {
            assert!(info.top() >= card.bottom(), "{label}");
            assert!(
                f32::from(info.center().x - card.center().x).abs() <= 0.5,
                "{label}"
            );
            assert!(
                info.left() >= inset && info.right() <= px(w) - inset,
                "{label}"
            );
        }
        toggle(&look, cx);
    }
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round3_square_info_is_inset_or_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (300, 300), true);
}

#[gpui::test]
fn round3_small_info_is_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (64, 64), false);
}

#[gpui::test]
fn round3_icon_info_is_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (256, 256), false);
}

#[gpui::test]
fn round3_wide_info_stays_clear_of_the_picture_border(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (2400, 300), false);
}

#[gpui::test]
fn round3_portrait_info_is_inset_or_centered_below(cx: &mut TestAppContext) {
    round3_picture_layout(cx, (180, 700), true);
}

#[gpui::test]
fn round4_info_keeps_barless_portrait_facts_readable(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_accessibility_activation();
    cx.simulate_scale_factor_change(2.);
    let mut narrow = Vec::new();
    for (w, h, text) in [(1280., 800., 14), (560., 720., 20)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| cx.set_global(crate::list::Typeface::omarchy_default().at_base(text)));
        for (iw, ih) in [(100, 2000), (1080, 8000), (800, 3200), (1170, 2532)] {
            picture(&look, cx, iw, ih);
            let card = cx.debug_bounds("pv1-card").expect("picture card");
            let raster = cx.debug_bounds("pv1-picture").expect("picture raster");
            assert!(cx.debug_bounds("pv1-bar").is_none(), "default name bar");
            assert!(cx.debug_bounds("pv1-close").is_none(), "default expansion");
            toggle(&look, cx);
            let info = cx.debug_bounds("pv1-info").expect("picture info");
            let (width, inset) =
                look.read_with(cx, |look, _| (look.scale.px(280.), look.scale.px(10.)));
            let case = format!("{iw}x{ih} at {w}x{h} text {text}: {info:?}, {card:?}");
            if f32::from(info.size.width - width).abs() > 0.5 {
                narrow.push(case.clone());
            } else if width + inset * 2. > card.size.width {
                let shift = f32::from(info.center().x - card.center().x);
                assert!(shift.abs() <= 0.5, "{case}");
            }
            assert!(info.left() >= px(0.) && info.top() >= px(0.), "{case}");
            assert!(info.right() <= px(w) && info.bottom() <= px(h), "{case}");
            assert_eq!(cx.debug_bounds("pv1-card"), Some(card));
            assert_eq!(cx.debug_bounds("pv1-picture"), Some(raster));
            check_picture_facts(cx, iw, ih);
            toggle(&look, cx);
        }
    }
    assert!(
        narrow.is_empty(),
        "portrait facts need the full panel width: {narrow:#?}"
    );
    cx.update(|window, _| window.remove_window());
}
