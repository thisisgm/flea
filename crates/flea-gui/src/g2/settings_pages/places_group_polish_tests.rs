//! Regression tests for Places action plate tonal focus contrast, HIT_MIN clamping, RTL narrow stacking/bidi wash, and narrow search field fit.
use super::{
    geometry::{self as g, GroupLayoutKind, Scale},
    marks::BIDI_EDGE_VISITS,
    places_group_interaction_tests::{add_font, open_settings, redraw},
};
use crate::{list::bench, palette::Theme};
use flea::jsondoc::Json;
use gpui::px;

#[test]
fn places_group_action_plate_enforces_hit_min_and_tonal_focus_contrast() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    for body in [9u32, 12] {
        let s = Scale::at(&bench::bench_typeface().at_base(body));
        assert!(GroupLayoutKind::InlineAction.title_height(1., s) >= crate::controls::HIT_MIN);
        assert!(
            GroupLayoutKind::StackedAction.title_height(1., s)
                >= s.line(g::GROUP_LINE) + s.of(g::GROUP_ACTION_GAP) + crate::controls::HIT_MIN
        );
        let (_view, mut cx, _) = open_settings(
            &mut app,
            Json::Null,
            super::tests::english(),
            (1280., 800.),
            body,
        );
        redraw(&mut cx);
        let plate = cx
            .debug_bounds("settings-group-action")
            .expect("action plate");
        assert!(
            plate.size.height >= px(crate::controls::HIT_MIN) - px(0.5),
            "body {body}: plate height {:?} < HIT_MIN",
            plate.size.height
        );
        cx.update(|window, _| window.remove_window());
    }

    let stock = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = stock.get("palettes").unwrap();
    for name in ["catppuccin-latte", "tokyo-night"] {
        let theme = Theme::from_text(palettes.get(name).unwrap().as_str().unwrap());
        let colors = crate::controls::Colors::for_theme(theme, theme.surface, theme.foreground);
        let surface = crate::palette::color(theme.surface).alpha(1.).quantized();
        let wash = crate::palette::color(crate::controls::row_wash(colors, true, false))
            .over(surface)
            .quantized();
        let plate = crate::palette::color(colors.secondary_focus[0]).quantized();
        let ratio = flea::theme::ratio(plate, wash);
        assert!(
            ratio >= 1.25,
            "{name}: focused group action plate contrast {ratio:.3}:1 must clear row wash"
        );
    }
}

#[test]
fn rtl_narrow_places_and_search_headings_align_right_and_keep_bidi_wash() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let (view, mut cx, _) = open_settings(
        &mut app,
        Json::Null,
        crate::row::fit_tests::catalog("ar"),
        (560., 720.),
        20,
    );
    redraw(&mut cx);
    view.read_with(&cx, |v, _| {
        let card = v.probe.bounds("card").unwrap();
        let clip = v.probe.bounds("pane-clip").unwrap();
        let pad = px(v.panel.scale.of(g::PAD_X));
        let content_left = clip.left() + pad;
        let content_right = card.right() - px(g::BORDER) - pad;
        let title = v.probe.bounds("group-title:0").expect("RTL title bounds");
        assert!(
            title.left() >= content_left - px(0.5) && title.right() <= content_right + px(0.5),
            "RTL title {title:?} outside [{content_left:?}, {content_right:?}]"
        );
        // Under window.layout_mirrored(), logical leading (content_left) mirrors to visual right;
        // a shrink-wrapped single-line heading must stay anchored at content_left and narrower than inner.
        assert!(
            (title.left() - content_left).abs() <= px(1.),
            "RTL stacked heading must anchor to logical leading edge: title={title:?} leading={content_left:?}"
        );
        assert!(
            title.size.width < (content_right - content_left) - px(20.),
            "single-line RTL heading must not stretch full width: title={title:?}"
        );
    });
    // Narrow further so the Arabic Places action stacks and verify heading stays anchored to logical leading.
    cx.simulate_resize(gpui::size(px(420.), px(720.)));
    redraw(&mut cx);
    view.read_with(&cx, |v, _| {
        let fav = v
            .panel
            .rows
            .iter()
            .position(|r| r.action == "addFavourite")
            .unwrap();
        assert_eq!(v.panel.group_layouts[fav], GroupLayoutKind::StackedAction);
        let clip = v.probe.bounds("pane-clip").unwrap();
        let pad = px(v.panel.scale.of(g::PAD_X));
        let title = v.probe.bounds("group-title:0").expect("stacked RTL title");
        assert!(
            (title.left() - (clip.left() + pad)).abs() <= px(1.),
            "stacked RTL heading must stay at logical leading edge: {title:?}"
        );
    });

    // Searching in Arabic matches a group heading whose non-lifted wash must still route through bidi_wash.
    let fav_ar = view.read_with(&cx, |v, _| {
        v.panel
            .rows
            .iter()
            .find(|r| r.action == "addFavourite")
            .unwrap()
            .label
            .resolve(&v.panel.catalog)
    });
    // Use a 2-char prefix that matches both a non-lifted group heading and rows below it.
    let prefix: String = fav_ar.chars().take(2).collect();
    view.update(&mut cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed(prefix);
        cx.notify();
    });
    BIDI_EDGE_VISITS.set(0);
    redraw(&mut cx);
    assert!(
        BIDI_EDGE_VISITS.get() > 0,
        "RTL search heading match must paint via bidi_wash"
    );
    cx.update(|window, _| window.remove_window());
}

#[test]
fn narrow_search_field_fits_favorites_without_clipping_and_scrolls_long_queries() {
    let mut app = bench::real_cx();
    add_font(&mut app);

    let (view, mut cx, _) = open_settings(
        &mut app,
        Json::Null,
        super::tests::english(),
        (560., 720.),
        20,
    );
    view.update(&mut cx, |v, cx| {
        v.panel.open_search();
        v.panel.query_changed("Favorites".into());
        cx.notify();
    });
    redraw(&mut cx);
    view.read_with(&cx, |v, _| {
        let scroll = v.editor.drawn.borrow().line.scroll;
        assert_eq!(
            scroll,
            px(0.),
            "Favorites must fit without clipping leading F"
        );
        let clear = v.probe.bounds("search-clear").unwrap();
        assert!(clear.size.width >= px(crate::controls::HIT_MIN));
        assert!(clear.size.height >= px(crate::controls::HIT_MIN));
    });

    view.update(&mut cx, |v, cx| {
        v.panel
            .query_changed("FavoritesAndMuchLongerSearchQuery".into());
        cx.notify();
    });
    redraw(&mut cx);
    assert!(
        view.read_with(&cx, |v, _| v.editor.drawn.borrow().line.scroll > px(0.)),
        "genuinely long query must still scroll"
    );
    cx.update(|window, _| window.remove_window());
}
