use super::{
    check_picture_facts, jsondoc, picture, px, size, toggle, Arc, Body, Entity, QuickLook, Shape,
    State, Subject, TestAppContext, VisualTestContext,
};
use gpui::AppContext;

#[gpui::test]
fn round2_office_info_keeps_the_conversion_cap_and_ignores_unready_pages(cx: &mut TestAppContext) {
    use crate::g2::doc_preview::{csv, office::OfficeView, Metrics, Palette};
    use flea::ui_logic_doc_preview::office::{Group, State as OfficeState};

    let (look, mut cx) =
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
            body: Body::Doc(super::super::super::doc::Doc {
                view: super::super::super::doc::View::Office(office.clone()),
                path: "/info/Report.docx".into(),
                page: 0,
            }),
        };
        (office, subject)
    });
    office.update(&mut cx, |office, cx| {
        office.office.state = OfficeState::Ready;
        office.office.group = Some(Group::Document);
        office.pdf.update(cx, |pdf, _| {
            pdf.first = Some(30);
            pdf.surface.sizes = vec![(600., 800.); 30];
        });
    });
    let detail =
        |cx: &mut VisualTestContext| look.read_with(cx, |look, cx| look.info_detail(&subject, cx));
    assert_eq!(detail(&mut cx), Some(("preview.fact.pages", "30+".into())));
    office.update(&mut cx, |office, cx| {
        office
            .pdf
            .update(cx, |pdf, _| pdf.surface.sizes.truncate(2));
    });
    assert_eq!(detail(&mut cx), Some(("preview.fact.pages", "2".into())));
    office.update(&mut cx, |office, _| {
        office.office.state = OfficeState::Converting
    });
    assert_eq!(detail(&mut cx), None);
    cx.update(|window, _| window.remove_window());
}

#[gpui::test]
fn round2_panel_paints_an_elevated_contrast_border_in_stock_and_tinted_themes(
    cx: &mut TestAppContext,
) {
    use flea::theme::ratio;

    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    for tokens in [
        "background = \"#101315\"\nforeground = \"#d4d7da\"",
        "background = \"#f5f6f9\"\nforeground = \"#1e2229\"",
        include_str!("../../../../../tests/fixtures/sunset/colors.toml"),
        include_str!("../../../../../tests/fixtures/cool-dawn/colors.toml"),
    ] {
        cx.update(|_, cx| cx.set_global(crate::palette::Theme::from_text(tokens)));
        picture(&look, &mut cx, 900, 660);
        toggle(&look, &mut cx);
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
        toggle(&look, &mut cx);
    }
    cx.update(|window, _| window.remove_window());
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

fn layout_cases(cx: &mut TestAppContext, image: (u32, u32)) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (look, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    cx.simulate_accessibility_activation();
    cx.simulate_scale_factor_change(2.);
    let settings = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).expect("name bar");
    for (w, h, text) in [(1280., 800., 14), (560., 720., 20)] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.update(|_, cx| {
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(text));
        });
        look.update(&mut cx, |look, cx| {
            look.apply_preview_settings(&settings, cx)
        });
        picture(&look, &mut cx, 900, 660);
        toggle(&look, &mut cx);
        assert!(
            cx.debug_bounds("pv1-info").is_some(),
            "large picture control"
        );
        picture(&look, &mut cx, image.0, image.1);
        check_picture(&look, &mut cx, image.0, image.1);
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
