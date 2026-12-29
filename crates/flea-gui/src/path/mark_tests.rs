//! The preview toggle's own marks: pixel-snapped evenodd frames at sizes 14 and 16, scalable elsewhere.
use super::{own_svg, MARK};

// Theme.chromeMarkSize at Omarchy's default text size 12, and a scaled non-snapped size.
const OMARCHY_MARK: f32 = 14.;
const SCALED_MARK: f32 = 20.;

// Sample: `<svg xmlns="..." viewBox="0 0 14 14" fill="currentColor"><path .../></svg>` -> 14.0.
fn view_box_side(svg: &str) -> f32 {
    let (_, rest) = svg.split_once(r#"viewBox="0 0 "#).expect("viewBox origin");
    let (dims, _) = rest.split_once('"').expect("viewBox end");
    let (w, h) = dims.split_once(' ').expect("viewBox width height");
    assert_eq!(w, h, "square viewBox expected: {dims}");
    w.parse().expect("numeric viewBox side")
}

// Sample: `<svg ...><path fill-rule="evenodd" d="M1 1h12v12H1zM2 2h6v10H2z"/></svg>` -> [1, 1, 12, 12, 1, 2, 2, 6, 10, 2].
fn path_numbers(svg: &str) -> Vec<f32> {
    let (_, rest) = svg.split_once(r#"d=""#).expect("path d attribute");
    let (path, _) = rest.split_once('"').expect("path d end");
    path.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|tok| !tok.is_empty())
        .map(|tok| tok.parse::<f32>().expect("numeric path coordinate"))
        .collect()
}

#[test]
fn preview_marks_are_distinct_evenodd_frames_at_all_sizes() {
    let eye = crate::g2::settings_pages::glyphs::svg("eye").map(|(key, _)| key);
    for side in [MARK, OMARCHY_MARK, SCALED_MARK] {
        let off = own_svg("preview-off", side).expect("the closed preview mark");
        let on = own_svg("preview-on", side).expect("the open preview mark");
        for (key, data) in [&off, &on] {
            let text = std::str::from_utf8(data).expect("the mark is text");
            assert!(text.starts_with("<svg "), "{key}");
            assert!(text.contains(r#"fill-rule="evenodd""#), "{key}");
            assert!(text.contains(r#"fill="currentColor""#), "{key}");
            assert_ne!(key.as_ref(), "flea-st1:eye");
            assert_ne!(Some(key), eye.as_ref());
        }
        assert_ne!(off.0, on.0, "the two states draw under their own keys");
        assert_ne!(off.1, on.1, "the two states draw different marks");
    }
    for name in ["preview-off", "preview-on"] {
        let default = own_svg(name, MARK).expect("the 16px mark");
        let omarchy = own_svg(name, OMARCHY_MARK).expect("the 14px mark");
        let scaled = own_svg(name, SCALED_MARK).expect("the 24-unit scalable mark");
        assert_ne!(default.0, omarchy.0);
        assert_ne!(omarchy.0, scaled.0);
        assert_ne!(default.0, scaled.0);
        assert_eq!(view_box_side(std::str::from_utf8(scaled.1).unwrap()), 24.);
    }
}

#[test]
fn preview_marks_land_on_whole_pixels_at_sizes_14_and_16() {
    let mut omarchy_face = crate::list::Typeface::omarchy_default();
    omarchy_face.body = gpui::px(12.);
    assert_eq!(
        crate::path::chrome::Sizes::at(&omarchy_face).mark,
        OMARCHY_MARK
    );
    assert_eq!(
        crate::path::chrome::Sizes::at(&crate::list::Typeface::omarchy_default()).mark,
        MARK
    );
    for side in [OMARCHY_MARK, MARK] {
        for name in ["preview-off", "preview-on"] {
            let (key, data) = own_svg(name, side).expect("snapped preview mark");
            let svg = std::str::from_utf8(data).expect("utf-8 svg");
            let scale = side / view_box_side(svg);
            let coords = path_numbers(svg);
            assert!(!coords.is_empty(), "{key} has path coordinates");
            for value in coords {
                let pixel = value * scale;
                assert!(
                    (pixel - pixel.round()).abs() < 1e-4,
                    "{key} at side {side}: coordinate {value} scales to fractional pixel {pixel}"
                );
            }
        }
    }
}

#[gpui::test]
fn chrome_preview_divider_sits_between_dual_and_preview_only_when_preview_shown(
    cx: &mut gpui::TestAppContext,
) {
    use crate::{
        path::{
            chrome::{ChromeView, Inputs},
            suggestions::Unranked,
            view::PathView,
        },
        window::startup::View,
    };
    use gpui::{px, size, AppContext};
    use std::sync::Arc;

    let (view, cx) = cx.add_window_view(|_, cx| {
        let catalog = Arc::new(crate::test_catalogs::english());
        let path = cx.new(|cx| PathView::new(catalog, Box::new(Unranked), cx));
        ChromeView::new(
            path,
            Inputs {
                view: View::List,
                preview: Some(true),
                sidebar: None,
                live: true,
                back: false,
                up: true,
                filter: false,
                sort: false,
                covered: false,
                corner: 0.,
                window: None,
            },
            cx,
        )
    });
    cx.simulate_resize(size(px(1200.), px(30.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let sep = cx
        .debug_bounds("chrome-preview-divider")
        .expect("preview separator drawn in List");
    let (dual, preview) = view.read_with(cx, |chrome, _| {
        let frame = chrome.frame.borrow();
        (
            frame.controls[8].bounds.expect("dual button bounds"),
            frame.controls[11].bounds.expect("preview button bounds"),
        )
    });
    assert!(
        sep.left() >= dual.right() && sep.right() <= preview.left(),
        "separator {sep:?} must sit between dual {dual:?} and preview {preview:?}"
    );

    view.update(cx, |chrome, cx| {
        chrome.inputs.view = View::Dual;
        chrome.inputs.preview = None;
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("chrome-preview-divider").is_none(),
        "no double separator when preview toggle is absent"
    );
}

#[test]
fn toolbar_shrinks_gaps_and_pads_below_edge_at_narrow_widths() {
    use crate::{
        list::{Metrics, Typeface},
        path::chrome::Sizes,
    };
    use gpui::px;

    let face = Typeface::omarchy_default();
    let edge = Metrics::for_typeface(&face).edge;
    let wide = Sizes::toolbar(&face, px(1200.), false);
    assert_eq!(wide, Sizes::at(&face));
    let tight = Sizes::toolbar(&face, px(380.), false);
    assert_eq!((tight.gap, tight.pad), (edge, 6.));
    let narrow = Sizes::toolbar(&face, px(356.), false);
    assert_eq!((narrow.gap, narrow.pad), (1., 1.));
    assert!(narrow.gap < edge && narrow.pad < edge);
    let cramped = Sizes::toolbar(&face, px(100.), false);
    assert_eq!((cramped.gap, cramped.pad), (0., 0.));
}
