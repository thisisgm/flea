//! Exercise the palette's rendered layout on the same text system that lays out the shortcut sheet.
use super::SheetView;
use crate::g2::settings_pages::{
    scroll_tests::{draw, notch},
    sheet::{Sheet, Sources},
    tests::english,
};
use crate::list::Typeface;
use flea::ui_logic_settings_pages::{palette::Eligibility, sheet::MenuEntry, Text};
use gpui::{font, px, size, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use std::borrow::Cow;

pub(super) fn test_app() -> TestAppContext {
    let platform = gpui_platform::current_platform(true).text_system();
    let app = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform)
        .build();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    app
}

pub(super) fn mounted(
    app: &mut TestAppContext,
    sheet: Sheet,
    width: f32,
    height: f32,
    base: u32,
) -> (Entity<SheetView>, VisualTestContext) {
    let (view, mut cx) = app.add_window_view(|window, cx| {
        window.set_layout_mirrored(sheet.catalog.locale().right_to_left);
        let mut view = SheetView::new(sheet, cx);
        view.typeface = Typeface {
            font: font("JetBrains Mono"),
            ..Typeface::omarchy_default().at_base(base)
        };
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(width), px(height)));
    draw(&mut cx);
    (view, cx)
}

pub(super) fn palette() -> Sheet {
    let menus = ["Sprocket large", "Sprocket medium", "Sprocket small"]
        .into_iter()
        .enumerate()
        .map(|(i, label)| MenuEntry {
            action: format!("fixture{i}"),
            label: Text::data(label.to_owned()),
            ..Default::default()
        })
        .chain([MenuEntry {
            action: "makeExecutable".into(),
            label: Text::Key("menu.row.make_executable"),
            ..Default::default()
        }])
        .collect();
    let sources = Sources {
        menus,
        ..Sources::default()
    };
    Sheet::new_palette("default", english(), sources, Eligibility::default())
}

pub(super) fn get(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

pub(super) fn query(view: &Entity<SheetView>, cx: &mut VisualTestContext, text: &str) {
    view.update(cx, |view, cx| {
        view.sheet.query_changed(text.to_owned());
        cx.notify();
    });
    draw(cx);
}

#[test]
fn palette_layout_hugs_filtered_results_and_keeps_the_search_at_one_height() {
    for width in [1280., 560.] {
        let mut app = test_app();
        let (view, mut cx) = mounted(&mut app, palette(), width, 800., 14);
        let full = get(&mut cx, "sheet-card");
        let search = get(&mut cx, "palette-search");
        assert_eq!(full.size.width, px(540.));
        assert_eq!(full.size.height, px(451.));
        assert_eq!(full.top(), px(96.));
        assert_eq!(search.left() - full.left(), px(16.));
        assert_eq!(full.right() - search.right(), px(16.));
        assert_eq!(get(&mut cx, "sheet-title").left(), search.left());
        assert_eq!(get(&mut cx, "palette-label-0").left(), search.left());
        assert_eq!(
            view.read_with(&cx, |view, _| view
                .probe
                .bounds("palette-heading-ink")
                .unwrap()
                .left()),
            search.left()
        );
        assert!(cx.debug_bounds("sheet-query-clear").is_none());

        for (text, count, delta) in [
            ("make executable", 1, 0.),
            ("sprocket", 3, 64.),
            ("zzzzzzzzzz", 0, 0.),
        ] {
            query(&view, &mut cx, text);
            let card = get(&mut cx, "sheet-card");
            assert_eq!(get(&mut cx, "palette-search"), search);
            assert_eq!(card.top(), full.top());
            assert_eq!(card.size.width, full.size.width);
            assert_eq!(
                view.read_with(&cx, |view, _| view.sheet.ranked.len()),
                count,
                "{text}"
            );
            assert_eq!(card.size.height, px(131. + delta));
            let (body, content) = view.read_with(&cx, |view, _| {
                (
                    view.probe.bounds("body").unwrap(),
                    view.probe.bounds("content").unwrap(),
                )
            });
            assert_eq!(body, content);
            assert_eq!(card.bottom() - body.bottom(), px(11.));
            assert!(cx.debug_bounds("sheet-query-clear").is_some());
            if count == 1 {
                assert_eq!(
                    get(&mut cx, "palette-action-makeExecutable").left(),
                    full.left() + px(1.)
                );
            }
            if count == 0 {
                assert_eq!(get(&mut cx, "palette-empty").left(), search.left());
            }
        }
    }
}

#[test]
fn palette_layout_at_narrow_large_text_fits_the_disabled_row_and_scrolls_to_its_end() {
    let mut app = test_app();
    let (view, mut cx) = mounted(&mut app, palette(), 560., 510., 20);
    let card = get(&mut cx, "sheet-card");
    let search = get(&mut cx, "palette-search");
    assert_eq!(card.left(), px(8.));
    assert_eq!(card.right(), px(552.));
    assert!(card.bottom() <= px(502.));
    let body = view.read_with(&cx, |view, _| view.probe.bounds("body").unwrap());
    assert_eq!(card.bottom() - body.bottom(), px(11.));
    let cue = get(&mut cx, "palette-scroll-cue");
    assert_eq!(cue.top(), body.bottom() + px(3.));
    assert_eq!((cue.left(), cue.right()), (body.left(), body.right()));
    assert_eq!(cue.size.height, px(1.));
    assert!(cx.debug_bounds("palette-scroll-top").is_none());
    let heading = get(&mut cx, "palette-heading-0");
    let first_row = get(&mut cx, "palette-action-carry");
    assert_eq!(heading.size.height, first_row.size.height);
    assert_eq!(heading.bottom(), first_row.top());

    let cursor = view.read_with(&cx, |view, _| view.sheet.cursor);
    cx.simulate_keystrokes("pagedown down");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        let selected = view.probe.bounds("palette-selected").unwrap();
        assert_eq!(view.sheet.cursor, cursor + 9);
        assert!(selected.top() >= body.top() && selected.bottom() <= body.bottom());
    });
    let cue = get(&mut cx, "palette-scroll-top");
    assert_eq!(cue.bottom(), body.top() - px(3.));
    assert_eq!((cue.left(), cue.right()), (body.left(), body.right()));
    assert_eq!(cue.size.height, px(1.));

    notch(&mut cx, body.center(), 1.);
    draw(&mut cx);
    let first = view.read_with(&cx, |view, _| view.sheet.scroll);
    assert!(first > 0.);
    notch(&mut cx, body.center(), 1000.);
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert!(view.sheet.scroll > first);
        let content = view.probe.bounds("content").unwrap();
        assert_eq!(content.bottom(), body.bottom());
    });
    assert!(cx.debug_bounds("palette-scroll-cue").is_none());
    query(&view, &mut cx, "");
    cx.simulate_keystrokes("pageup up");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert_eq!(view.sheet.cursor + 1, view.sheet.ranked.len());
        assert_eq!(
            view.probe.bounds("palette-selected").unwrap().bottom(),
            body.bottom()
        );
    });

    query(&view, &mut cx, "focus the preview");
    let label = get(&mut cx, "palette-label-0");
    let reason = get(&mut cx, "palette-reason-0");
    let keys = get(&mut cx, "palette-keys-0");
    let ink = view.read_with(&cx, |view, _| {
        view.probe.bounds("palette-label-ink").unwrap()
    });
    assert_eq!(ink.left(), search.left());
    assert!(ink.right() <= label.right());
    assert_eq!(keys.right(), search.right());
    assert!(reason.left() > label.right() && keys.left() > reason.right());
    assert!(
        reason.size.width >= px(160.),
        "disabled explanation has room: {reason:?}"
    );
    assert!((keys.center().y - reason.center().y).abs() <= px(0.5));
    assert_eq!(get(&mut cx, "palette-search"), search);
}

#[test]
fn palette_arabic_prefix_keeps_the_joined_label_and_washes_its_right_edge() {
    let catalog = crate::row::fit_tests::catalog("ar");
    assert!(catalog.locale().right_to_left);
    let label = catalog.tr("keys.action.focusPreview");
    let prefix = label.split_whitespace().next().unwrap();
    let sheet = Sheet::new_palette(
        "default",
        catalog,
        Sources::default(),
        Eligibility::default(),
    );
    let mut app = test_app();
    let (view, mut cx) = mounted(&mut app, sheet, 560., 510., 20);
    query(&view, &mut cx, prefix);
    let (text, wash) = cx.update(|window, cx| {
        let view = view.read(cx);
        assert_eq!(view.sheet.ranked[0].action, "focusPreview");
        assert_eq!(
            view.sheet.palette_highlight(0).0,
            &[(0, prefix.chars().count())]
        );
        let layout = view.palette_label_layout.borrow();
        let layout = layout.as_ref().unwrap();
        let first = layout.position_for_index(0).unwrap().x;
        let last = label.char_indices().next_back().unwrap().0;
        let last = layout.position_for_index(last).unwrap().x;
        assert!(first > last, "the logical prefix is on the visual right");
        let ink = super::Ink::inherited(&window.text_style(), crate::palette::Theme::default());
        let state = if view.sheet.cursor == 0 && view.sheet.browsed {
            2
        } else {
            0
        };
        let row = super::palette::palette_rows(&ink)[state];
        (
            layout.bounds(),
            super::palette::match_wash(row.surface, row.accent),
        )
    });
    let (scale, quads) = crate::presentation::frame_gate::capture(&mut cx);
    let wash = quads
        .iter()
        .find(|quad| quad.background.as_solid() == Some(wash))
        .unwrap_or_else(|| panic!("Arabic wash {wash:?} missing from {quads:?}"))
        .bounds;
    assert!(wash.size.width.0 > 1. && wash.size.width.0 < f32::from(text.size.width) * scale);
}

#[test]
fn palette_layout_fits_long_matched_labels_with_and_without_reason_and_keys() {
    for (height, base) in [(720., 14), (510., 20)] {
        let mut app = test_app();
        let (view, mut cx) = mounted(&mut app, palette(), 560., height, base);
        for disabled in [false, true] {
            let prefix = if disabled {
                "Focus the preview"
            } else {
                "Make executable"
            };
            query(&view, &mut cx, prefix);
            let full = format!(
                "{prefix} {}",
                "of this extraordinarily long command ".repeat(5)
            );
            view.update(&mut cx, |view, cx| {
                let row = &mut view.sheet.ranked[0];
                row.disabled = disabled;
                row.label = Text::data(&full);
                row.reason = Text::data("Open the preview before using this command".repeat(3));
                cx.notify();
            });
            for selected in [true, false] {
                view.update(&mut cx, |view, cx| {
                    view.sheet.browsed = selected;
                    cx.notify();
                });
                draw(&mut cx);
                let label = get(&mut cx, "palette-label-0");
                let ink = view.read_with(&cx, |view, _| {
                    view.probe.bounds("palette-label-ink").unwrap()
                });
                assert!(ink.size.width > px(0.) && ink.right() <= label.right());
                let painted = view.read_with(&cx, |view, _| {
                    view.palette_label_layout.borrow().as_ref().unwrap().text()
                });
                assert!(
                    painted.starts_with(prefix) && painted.ends_with('\u{2026}'),
                    "{painted:?}"
                );
                if disabled {
                    let reason = get(&mut cx, "palette-reason-0");
                    let keys = get(&mut cx, "palette-keys-0");
                    assert!(label.right() < reason.left() && reason.right() < keys.left());
                    assert_eq!(keys.right(), get(&mut cx, "palette-search").right());
                    assert!((keys.center().y - reason.center().y).abs() <= px(0.5));
                }
            }
        }
    }
}

#[test]
fn palette_contrast_covers_every_stock_theme_and_row_state() {
    use super::palette::{keycap_ink, match_wash, palette_rows};
    use crate::g2::settings_pages::seams::Ink;
    use crate::palette::{color, on_ground, Theme};
    use flea::theme::ratio;

    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    for (name, spec) in palettes {
        let ink = Ink::inherited(
            &Default::default(),
            Theme::from_text(spec.as_str().unwrap()),
        );
        let rows = palette_rows(&ink);
        assert!(
            ratio(color(rows[0].surface), color(rows[2].surface)) >= 1.4,
            "{name}"
        );
        for (state, row) in ["plain", "hover", "selected"].into_iter().zip(rows) {
            let check = |ink, ground, floor, part| {
                let actual = ratio(color(ink).quantized(), color(ground).quantized());
                assert!(
                    actual >= floor,
                    "{name} {state} {part}: {actual:.2} < {floor}"
                );
            };
            check(row.controls.focus, row.surface, 3., "focus edge");
            let wash = match_wash(row.surface, row.accent);
            for disabled in [false, true] {
                let label = if disabled {
                    row.controls.disabled_ink
                } else {
                    row.foreground
                };
                check(label, row.surface, 4.5, "label and disabled reason");
                check(
                    on_ground(label, color(wash).quantized(), 4.65),
                    wash,
                    4.5,
                    "match",
                );
                for matched in [false, true] {
                    let chip = keycap_ink(&row, disabled, matched);
                    check(chip.text, chip.fill, 4.5, "keycap text");
                    check(chip.border, row.surface, 3., "outside keycap border");
                    check(chip.border, chip.fill, 3., "inside keycap border");
                    check(
                        on_ground(chip.text, color(chip.wash).quantized(), 4.65),
                        chip.wash,
                        4.5,
                        "keycap match",
                    );
                }
            }
        }
    }
}

#[test]
fn palette_layout_keeps_the_legacy_shortcut_card_geometry() {
    let mut app = test_app();
    let sheet = Sheet::new("default", english(), Sources::default());
    let (_, mut cx) = mounted(&mut app, sheet, 1280., 800., 14);
    let card = get(&mut cx, "sheet-card");
    assert_eq!((card.left(), card.top()), (px(326.), px(58.)));
    assert_eq!(card.size, size(px(628.), px(684.)));
}

#[path = "palette_bidi_tests.rs"]
mod bidi;
