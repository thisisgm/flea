use super::*;
use gpui::{Bounds, Modifiers, MouseButton, Point, TestAppContext};

pub(crate) fn assert_option_fits(
    window: &Window,
    face: &crate::list::Typeface,
    card: gpui::Bounds<Pixels>,
    option: gpui::Bounds<Pixels>,
    label: &str,
) {
    let metrics = SegmentMetrics::scaled(f32::from(face.body) / 14.);
    let required = px(SegmentedTrack::label_width(label, face, window) + 2. * metrics.pad);
    assert!(
        option.size.width >= required,
        "{label}: {option:?} needs {required:?}"
    );
    assert!(
        card.left() <= option.left() && option.right() <= card.right(),
        "{label} escapes {card:?}: {option:?}"
    );
}

pub(crate) fn segment_hit_points(
    targets: &[Bounds<Pixels>],
    thumb_height: f32,
) -> Vec<Point<Pixels>> {
    let minimum = px(HIT_MIN);
    targets
        .iter()
        .enumerate()
        .map(|(i, hit)| {
            assert!(
                hit.size.width >= minimum && hit.size.height >= minimum,
                "option {i} is clipped below the minimum: {hit:?}"
            );
            assert!(
                targets[..i].iter().all(|other| !hit.intersects(other)),
                "option {i} overlaps a sibling"
            );
            let at = gpui::point(hit.center().x, hit.top() + px(0.5));
            assert!(at.y < hit.center().y - px(thumb_height) / 2.);
            at
        })
        .collect()
}

const LABELS: [&str; 4] = ["Off", "Sort", "View", "Both"];

struct TrackFixture {
    track: SegmentedTrack,
    selected: usize,
}

impl Render for TrackFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().items_start().child(self.track.well().children(
            LABELS.into_iter().enumerate().map(|(index, label)| {
                let selected = index == self.selected;
                let enabled = index != 3;
                let option = div()
                    .id(index)
                    .debug_selector(move || format!("stop-{index}"));
                let mut option = self.track.option(
                    option,
                    SegmentedTrack::label(label.into(), selected),
                    selected,
                    enabled,
                    true,
                );
                assert_eq!(option.style().mouse_cursor, None);
                option
            }),
        ))
    }
}

#[gpui::test]
fn borderless_track_keeps_stops_stable_and_paints_pointer_feedback(cx: &mut TestAppContext) {
    let theme = crate::palette::Theme::default();
    let colors = Colors::for_theme(theme, theme.background, theme.foreground);
    let metrics = SegmentMetrics::scaled(1.);
    for corner in [0., 6.] {
        let (view, mut cx) = cx.add_window_view(|window, _| {
            window.set_scale_factor(1.);
            TrackFixture {
                track: SegmentedTrack {
                    colors,
                    corner,
                    metrics,
                },
                selected: 0,
            }
        });
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx);
                window.painted_quads()
            })
        };
        let stops = |cx: &mut gpui::VisualTestContext| {
            ["stop-0", "stop-1", "stop-2", "stop-3"].map(|id| cx.debug_bounds(id).unwrap())
        };
        draw(&mut cx);
        let bounds = stops(&mut cx);
        for selected in 0..4 {
            view.update(&mut cx, |view, cx| {
                view.selected = selected;
                cx.notify();
            });
            let quads = draw(&mut cx);
            assert_eq!(stops(&mut cx), bounds);
            let well = quads
                .iter()
                .find(|q| q.background.as_solid() == Some(colors.segments.well))
                .unwrap();
            let inside: Vec<_> = quads
                .iter()
                .filter(|q| well.bounds.intersects(&q.bounds))
                .collect();
            assert_eq!(inside.len(), 2, "only the well and thumb paint");
            let thumb = inside
                .iter()
                .find(|q| {
                    q.background.as_solid()
                        == Some(if selected == 3 {
                            colors.segments.ghost
                        } else {
                            colors.segments.thumb
                        })
                })
                .unwrap();
            let (well_radius, thumb_radius) = if corner == 0. { (0., 0.) } else { (8., 5.) };
            for (quad, radius) in [(well, well_radius), (*thumb, thumb_radius)] {
                let border = quad.border_widths;
                assert_eq!(
                    [border.top.0, border.right.0, border.bottom.0, border.left.0],
                    [0.; 4]
                );
                let radii = quad.corner_radii;
                assert_eq!(
                    [
                        radii.top_left.0,
                        radii.top_right.0,
                        radii.bottom_right.0,
                        radii.bottom_left.0
                    ],
                    [radius; 4]
                );
            }
            assert_eq!(thumb.bounds.center(), bounds[selected].center().scale(1.));
            assert_eq!(thumb.bounds.size.height.0, metrics.thumb_h);
            assert_eq!(thumb.bounds.top().0 - well.bounds.top().0, metrics.inset);
            assert_eq!(
                well.bounds.bottom().0 - thumb.bounds.bottom().0,
                metrics.inset
            );
            assert_eq!(
                bounds[0].left() - px(well.bounds.left().0),
                px(metrics.inset)
            );
            assert_eq!(
                px(well.bounds.right().0) - bounds[3].right(),
                px(metrics.inset)
            );
            for pair in bounds.windows(2) {
                assert_eq!(pair[1].left() - pair[0].right(), px(metrics.gap));
            }
        }
        let position = bounds[1].center();
        cx.simulate_mouse_move(position, None, Modifiers::none());
        assert!(draw(&mut cx)
            .iter()
            .any(|q| q.background.as_solid() == Some(colors.segments.hover)));
        cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
        assert!(draw(&mut cx)
            .iter()
            .any(|q| q.background.as_solid() == Some(colors.segments.press)));
        assert_eq!(stops(&mut cx), bounds);
        let position = bounds[3].center();
        cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(position, None, Modifiers::none());
        assert!(draw(&mut cx)
            .iter()
            .any(|q| q.background.as_solid() == Some(colors.segments.ghost)));
        cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::none());
        assert!(!draw(&mut cx).iter().any(|q| {
            [
                colors.segments.press,
                colors.segments.hover,
                colors.segments.thumb_press,
            ]
            .contains(&q.background.as_solid().unwrap_or_default())
        }));
    }
}

#[test]
fn persian_and_rtl_leading_digit_segments_keep_digits_in_shaping_and_layout() {
    let fa_160 = "\u{06f1}\u{06f6}\u{06f0} \u{067e}\u{06cc}\u{06a9}\u{0633}\u{0644}";
    let fa_224 = "\u{06f2}\u{06f2}\u{06f4} \u{067e}\u{06cc}\u{06a9}\u{0633}\u{0644}";
    let latin_224 = "224 \u{067e}\u{06cc}\u{06a9}\u{0633}\u{0644}";
    let word_only = "\u{067e}\u{06cc}\u{06a9}\u{0633}\u{0644}";

    assert!(bidi_segment_label(fa_160).starts_with('\u{200f}'));
    assert!(bidi_segment_label(latin_224).starts_with('\u{200f}'));
    assert_eq!(bidi_segment_label("160 px").as_ref(), "160 px");
    assert_eq!(bidi_segment_label(word_only).as_ref(), word_only);

    let mut app = crate::list::bench::real_cx();
    let (_view, mut cx) = app.add_window_view(|_, _| gpui::Empty);
    let face = crate::list::bench::bench_typeface();
    cx.update(|window, _| {
        let bare_w = SegmentedTrack::label_width(word_only, &face, window);
        for sample in [fa_160, fa_224, latin_224] {
            let shaped = bidi_segment_label(sample);
            let run = gpui::TextRun {
                len: shaped.len(),
                font: face.font.clone(),
                ..Default::default()
            };
            let line = window
                .text_system()
                .shape_line(shaped.as_ref().to_owned().into(), face.caption, &[run], None);
            let total_glyphs: usize = line.runs.iter().map(|r| r.glyphs.len()).sum();
            assert!(
                total_glyphs >= 4,
                "{sample:?}: digits missing from shaped runs ({total_glyphs} glyphs)"
            );
            let full_w = SegmentedTrack::label_width(sample, &face, window);
            assert!(
                full_w > bare_w + 5.,
                "{sample:?}: width {full_w} should exceed bare word {bare_w}"
            );
        }
        // Also verify picker.browser.selected_none ("0 selected" in Persian) keeps its leading digit.
        let none = "\u{06f0} \u{0627}\u{0646}\u{062a}\u{062e}\u{0627}\u{0628}\u{200c}\u{0634}\u{062f}\u{0647}";
        let run = gpui::TextRun {
            len: none.len(),
            font: face.font.clone(),
            ..Default::default()
        };
        let line = window
            .text_system()
            .shape_line(none.into(), face.caption, &[run], None);
        assert!(
            line.runs
                .iter()
                .flat_map(|r| &r.glyphs)
                .any(|g| g.index == 0),
            "picker.browser.selected_none must retain its leading Persian digit"
        );
    });
}
