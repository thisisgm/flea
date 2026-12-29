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

/// The box an absolute or relative path of straight lines covers, without its stroke.
fn path_box(path: &str) -> [f32; 4] {
    let (mut at, mut start, mut covered) = ((0., 0.), (0., 0.), [f32::MAX, f32::MAX, 0., 0.]);
    let mut rest = path;
    while let Some(first) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        let command = rest.as_bytes()[first] as char;
        rest = &rest[first + 1..];
        let end = rest.find(|c: char| c.is_ascii_alphabetic());
        let numbers = rest[..end.unwrap_or(rest.len())].replace('-', " -");
        let numbers: Vec<f32> = numbers
            .split_whitespace()
            .map(|text| text.parse().unwrap())
            .collect();
        match command {
            'H' => at.0 = numbers[0],
            'V' => at.1 = numbers[0],
            'h' => at.0 += numbers[0],
            'v' => at.1 += numbers[0],
            'z' => at = start,
            'M' | 'm' | 'L' | 'l' => {
                for pair in numbers.chunks(2) {
                    let from = if command.is_lowercase() { at } else { (0., 0.) };
                    at = (from.0 + pair[0], from.1 + pair[1]);
                }
                if command.eq_ignore_ascii_case(&'m') {
                    start = at;
                }
            }
            other => panic!("{other} in {path}"),
        }
        covered = [
            covered[0].min(at.0),
            covered[1].min(at.1),
            covered[2].max(at.0),
            covered[3].max(at.1),
        ];
    }
    covered
}

#[test]
fn the_window_marks_share_one_box_and_one_stroke_at_every_size() {
    let part = |svg: &str, name: &str| {
        let (_, rest) = svg.split_once(&format!(r#"{name}=""#))?;
        Some(rest.split_once('"')?.0.to_owned())
    };
    for (side, near, far, stroke) in [
        (OMARCHY_MARK, 2., 12., 1.),
        (MARK, 3., 13., 1.5),
        (23., 4., 20., 2.),
    ] {
        let mut keys = std::collections::HashSet::new();
        for name in [
            "minimize",
            "maximize",
            "restore",
            "fullscreen",
            "unfullscreen",
            "close",
        ] {
            let (key, data) = own_svg(&format!("window-{name}"), side).unwrap();
            let svg = std::str::from_utf8(data).unwrap();
            assert!(keys.insert(key.clone()), "{key} is drawn twice");
            let mut covered = path_box(&part(svg, "d").unwrap());
            match part(svg, "stroke-width") {
                Some(width) => {
                    assert_eq!(width.parse::<f32>().unwrap(), stroke, "{key}");
                    // A square cap on a diagonal reaches past its end by the stroke's own half diagonal.
                    let diagonal = if name == "close" { 2_f32.sqrt() } else { 1. };
                    let reach = stroke / 2. * diagonal;
                    covered = [
                        covered[0] - reach,
                        covered[1] - reach,
                        covered[2] + reach,
                        covered[3] + reach,
                    ];
                }
                None => {
                    let numbers = path_numbers(svg);
                    // Whole device pixels at scale 2, and a wall as thick as every other mark's.
                    assert!(numbers.iter().all(|n| (n * 2.).fract() == 0.), "{key}");
                    assert!(
                        numbers.contains(&stroke) || numbers.contains(&-stroke) || {
                            let wall = near + stroke;
                            numbers.contains(&wall) || numbers.contains(&(far - stroke))
                        }
                    );
                }
            }
            let top = if name == "minimize" {
                far - stroke
            } else {
                near
            };
            for (got, want) in covered.into_iter().zip([near, top, far, far]) {
                assert!((got - want).abs() < 0.03, "{key}: {covered:?}");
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
                shaded: false,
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
        path::chrome::{Extra, Sizes},
    };
    use gpui::px;

    let face = Typeface::omarchy_default();
    let edge = Metrics::for_typeface(&face).edge;
    let wide = Sizes::toolbar(&face, px(1200.), false, Extra::default());
    assert_eq!(wide, Sizes::at(&face));
    let tight = Sizes::toolbar(&face, px(380.), false, Extra::default());
    assert_eq!((tight.gap, tight.pad), (edge, 6.));
    let narrow = Sizes::toolbar(&face, px(356.), false, Extra::default());
    assert_eq!((narrow.gap, narrow.pad), (1., 1.));
    assert!(narrow.gap < edge && narrow.pad < edge);
    let cramped = Sizes::toolbar(&face, px(100.), false, Extra::default());
    assert_eq!((cramped.gap, cramped.pad), (0., 0.));
}
