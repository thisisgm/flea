//! The text and diff viewports: where each sits in the card and how much content it scrolls over.
use super::{look, scroller::View, Body, QuickLook};
use flea::ui_logic_preview_core::scroll;
use gpui::{div, prelude::*, px, Bounds, Font, Pixels, Window};
use std::ops::Range;

/// A clipped viewport inside the card's frame: top and bottom insets, the same inset at both sides.
pub(super) fn pane(top: f32, side: f32, bottom: f32) -> gpui::Div {
    div()
        .absolute()
        .top(px(top))
        .left(px(side))
        .right(px(side))
        .bottom(px(bottom))
        .overflow_hidden()
}

impl View {
    pub(super) fn diff_rows(
        &self,
        y: f64,
        count: usize,
        s: crate::g2::type_scale::TypeScale,
    ) -> Range<usize> {
        let height = f64::from(f32::from(self.bounds.size.height)).max(0.);
        let (first, last) = scroll::rows_in_view(
            scroll::bounded(y, self.content_h, height),
            f64::from(s.of(look::DIFF_MARGIN)),
            f64::from(s.of(look::DIFF_LINE)),
            height,
            count,
        );
        first..last
    }
}

/// One maximum per open patch, font and body size. Only rows entering the viewport need shaping.
#[derive(Default)]
pub(super) struct DiffWidths {
    font: Option<Font>,
    body_bits: u32,
    visible: Range<usize>,
    widest: f64,
}

impl DiffWidths {
    fn measure(
        &mut self,
        font: Font,
        body: f32,
        visible: Range<usize>,
        mut width: impl FnMut(usize) -> f64,
    ) -> f64 {
        let body_bits = body.to_bits();
        if self.font.as_ref() != Some(&font) || self.body_bits != body_bits {
            self.font = Some(font);
            self.body_bits = body_bits;
            self.visible = 0..0;
            self.widest = 0.;
        }
        for index in visible.clone() {
            if !self.visible.contains(&index) {
                self.widest = self.widest.max(width(index));
            }
        }
        self.visible = visible;
        self.widest
    }
}

impl QuickLook {
    /// The text or diff viewport in window coordinates, and the content it scrolls over; other kinds have none.
    pub(super) fn viewport(&mut self, card: Bounds<Pixels>, window: &mut Window) -> Option<View> {
        if let Some(view) = self.picture_viewport(card) {
            return Some(view);
        }
        let s = self.scale;
        let border = if self.expanded { 0. } else { 1. };
        let inner = Bounds::new(
            card.origin + gpui::point(px(border), px(border)),
            card.size - gpui::size(px(2. * border), px(2. * border)),
        );
        let rect = |top: f32, side: f32, bottom: f32| {
            Bounds::new(
                inner.origin + gpui::point(px(side), px(top)),
                inner.size - gpui::size(px(2. * side), px(top + bottom)),
            )
        };
        match &self.subject.as_ref()?.body {
            Body::Text { lines, .. } => Some(View {
                bounds: rect(
                    look::bar_height(s) + s.of(look::PAD),
                    s.of(look::PAD),
                    s.of(look::TEXT_VIEW_BOTTOM),
                ),
                content_w: 0.,
                content_h: lines.len() as f64 * f64::from(s.of(look::TEXT_LINE)),
                sideways: false,
            }),
            Body::Diff { rows, .. } => {
                let mut view = View {
                    bounds: rect(look::bar_height(s) - border, 0., 0.),
                    content_w: 0.,
                    content_h: 2. * f64::from(s.of(look::DIFF_MARGIN))
                        + rows.len() as f64 * f64::from(s.of(look::DIFF_LINE)),
                    sideways: true,
                };
                let visible = view.diff_rows(self.scroll.y, rows.len(), s);
                let style = window.text_style();
                let widest =
                    self.diff_widths
                        .measure(style.to_run(0).font, s.body, visible, |index| {
                            let line = &rows[index].text;
                            let run = style.to_run(line.len());
                            let width = window
                                .text_system()
                                .layout_line(line, px(s.body), &[run], None)
                                .width;
                            f64::from(f32::from(width))
                        });
                view.content_w =
                    f64::from(s.of(look::DIFF_TEXT)) + widest + f64::from(s.of(look::DIFF_END_PAD));
                Some(view)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[gpui::test]
fn quick_look_controls_and_content_meet_at_the_bar_divider(cx: &mut gpui::TestAppContext) {
    use super::Subject;
    use flea::ui_logic_preview_core::{kinds::State, rect::Shape};
    use std::sync::Arc;

    cx.update(|cx| cx.set_reduce_motion(true));
    let (view, mut cx) =
        cx.add_window_view(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let text = Body::Text {
        lines: vec!["first".into()],
        count: "1 line".into(),
    };
    let diff = Body::Diff {
        title: "Compare".into(),
        copy: "Copy Patch".into(),
        rows: Vec::new(),
    };
    let refused = Body::Refused {
        title: "Compare".into(),
        sentence: "Identical".into(),
    };
    for body in [text, diff, refused] {
        let subject = Subject {
            hidden: false,
            name: "notes.txt".into(),
            icon: "text-plain".into(),
            mode: 0o100644,
            state: State::Text,
            shape: Shape::unknown(State::Text),
            body,
        };
        view.update(&mut cx, |view, cx| view.open(subject, true, cx));
        for (base, height, slot, icon, line) in [
            (10, 25., 24., 11., 14.),
            (14, 30., 24., 16., 20.),
            (20, 43., 34., 23., 29.),
        ] {
            cx.update(|window, cx| {
                cx.set_global(crate::list::Typeface::omarchy_default().at_base(base));
                window.refresh();
                window.draw(cx);
            });
            let bar = cx.debug_bounds("pv1-bar").unwrap();
            let close = cx.debug_bounds("pv1-close").unwrap();
            assert_eq!(bar.size.height, px(height));
            assert_eq!(close.size.width, px(slot));
            let mark = view.read_with(&cx, |view, _| {
                view.observations.borrow().bar_mark.as_ref().unwrap().2
            });
            assert_eq!(mark.size, gpui::size(px(icon), px(icon)));
            assert_eq!(close.top(), bar.top());
            assert_eq!(close.bottom(), bar.bottom() - px(1.));
            let viewport = view.read_with(&cx, |view, _| view.scroll.view);
            match viewport {
                Some(v) if v.sideways => assert_eq!(v.bounds.top(), bar.bottom()),
                Some(v) => {
                    assert_eq!(v.bounds.top(), bar.bottom() + px(base as f32));
                    let first = cx.debug_bounds("pv1-line-0").unwrap();
                    assert_eq!(first.top(), v.bounds.top());
                    assert_eq!(first.size.height, px(line));
                    assert_eq!(v.content_h, f64::from(line));
                }
                None => assert_eq!(cx.debug_bounds("pv1-recipe").unwrap().top(), bar.bottom()),
            }
        }
    }
    cx.update(|window, _| window.remove_window());
}

#[cfg(test)]
#[test]
fn compare_measures_entering_rows_and_resets_when_the_font_or_size_changes() {
    let mut widths = DiffWidths::default();
    let face = gpui::font("JetBrains Mono");
    let body = 14.;
    let mut measured = Vec::new();
    let lines = ["abcdef", "界界界界", "ab"];
    let mut measure = |i: usize| {
        measured.push(i);
        crate::row::cell_count(lines[i]) as f64 * 10.
    };
    assert_eq!(widths.measure(face.clone(), body, 0..1, &mut measure), 60.);
    assert_eq!(widths.measure(face.clone(), body, 0..2, &mut measure), 80.);
    assert_eq!(widths.measure(face.clone(), body, 0..2, &mut measure), 80.);
    assert_eq!(widths.measure(face.clone(), body, 2..3, &mut measure), 80.);
    assert_eq!(measured, vec![0, 1, 2]);
    assert_eq!(widths.measure(face, 16., 2..3, |_| 24.), 24.);
    assert_eq!(widths.measure(gpui::font("Other"), 16., 2..3, |_| 15.), 15.);
}

#[cfg(test)]
#[test]
fn compare_scroll_reaches_the_shaped_end_and_resets_on_the_next_patch() {
    use super::Subject;
    use flea::ui_logic_preview_core::{
        compare::{DiffRow, Kind},
        kinds::State,
        rect::Shape,
    };
    use gpui::{point, size};
    use std::sync::Arc;

    let mut cx = crate::list::bench::real_cx();
    let handle = cx.add_window(|_, _| QuickLook::new(Arc::new(crate::test_catalogs::english())));
    let subject = |lines: &[&str]| Subject {
        name: "patch".into(),
        hidden: false,
        icon: "text-plain".into(),
        mode: 0o100644,
        state: State::Text,
        shape: Shape::unknown(State::Text),
        body: Body::Diff {
            title: "Compare".into(),
            copy: "Copy Patch".into(),
            rows: lines
                .iter()
                .map(|text| DiffRow {
                    kind: Kind::Context,
                    old_no: 1,
                    new_no: 1,
                    text: (*text).into(),
                })
                .collect(),
        },
    };
    handle
        .update(&mut cx, |look, window, cx| {
            let card = Bounds::new(point(px(0.), px(0.)), size(px(240.), px(180.)));
            let ascii = "i".repeat(100);
            let wide = "界".repeat(90);
            let width = |line: &str| {
                let run = window.text_style().to_run(line.len());
                let pixels = window
                    .text_system()
                    .layout_line(line, px(look::BODY), &[run], None)
                    .width;
                f64::from(f32::from(pixels))
            };
            let longest = width(&wide).max(width(&ascii));
            look.open(subject(&[&ascii, &wide]), true, cx);
            let view = look.viewport(card, window).unwrap();
            look.scroll.x = f64::MAX;
            look.scroll.fit(view);
            let right = look.scroll.x + f64::from(f32::from(view.bounds.size.width));
            assert_eq!(
                right,
                f64::from(look::DIFF_TEXT) + longest + f64::from(look::DIFF_END_PAD)
            );
            look.open(subject(&["x"]), true, cx);
            let short = look.viewport(card, window).unwrap();
            assert!(short.content_w < view.content_w);
            assert_eq!(look.scroll.x, 0.);
        })
        .unwrap();
}
