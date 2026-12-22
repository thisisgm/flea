//! The hero's column inside the pane the layout gave it: the mark, the caption's slot and the key hint that fit.
use super::super::caption::{Place, Slot};
use super::super::mark::{Spiral, HERO};
use super::super::{empty_omi, observe::Paint};
use crate::feedback::spinner::Crawl;
use gpui::{div, prelude::*, px, Div, Hsla, Pixels, SharedString, Size};
use std::rc::Rc;

/// The room the column keeps from every pane edge.
const MARGIN: f32 = 12.;
/// The still column's share of the free height above it; the rest goes below, so it reads as centred.
const LIFT: f32 = 0.47;

pub(super) enum Mark {
    Omi(Rc<Crawl>, Hsla),
    Still { side: f32, ink: Hsla },
}

pub(super) struct Hint {
    pub text: SharedString,
    pub width: f32,
    pub size: Pixels,
    pub color: Hsla,
}

pub(super) struct Stack {
    pub mark: Mark,
    pub gap: f32,
    pub line: Pixels,
    pub widest: f32,
    pub place: Place,
    pub hint: Option<Hint>,
    pub painted: Paint,
}

impl Stack {
    /// A short or narrow pane drops the hint first and then the still mark, never the words.
    pub fn render(self, pane: Size<Pixels>) -> Div {
        let Self {
            mark,
            gap,
            line,
            widest,
            place,
            hint,
            painted,
        } = self;
        let room = [pane.width, pane.height].map(|side| f32::from(side) - 2. * MARGIN);
        let words = f32::from(line);
        let (side, omi) = match &mark {
            Mark::Omi(..) => (HERO, true),
            Mark::Still { side, .. } => (*side, false),
        };
        let marked = omi || (side <= room[0] && side + gap + words <= room[1]);
        let mut tall = words + if marked { side + gap } else { 0. };
        let hint =
            hint.filter(|hint| hint.width <= room[0] && tall + gap + words <= room[1] && marked);
        if hint.is_some() {
            tall += gap + words;
        }
        let above = ((f32::from(pane.height) - tall) * LIFT).max(0.);
        let slot = div()
            .relative()
            .debug_selector(|| "fb1-hero-mark".into())
            .map(|slot| match mark {
                Mark::Omi(mark, accent) => slot
                    .text_color(accent)
                    .child(empty_omi::Slot { mark, side }),
                Mark::Still { ink, .. } => slot.text_color(ink).child(Spiral {
                    side,
                    drawn: 1.,
                    opacity: 1.,
                    ink,
                }),
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .map(|pane| {
                if omi {
                    pane.justify_center()
                } else {
                    pane.pt(px(above))
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .h(px(tall))
                    .flex_shrink_0()
                    .gap(px(gap))
                    .when(marked, |column| {
                        column.child(painted.watch(slot, "mark", SharedString::default()))
                    })
                    .child(
                        div()
                            .relative()
                            .debug_selector(|| "fb1-hero-caption".into())
                            .child(Slot {
                                place,
                                width: widest.min(room[0].max(0.)),
                                line,
                            }),
                    )
                    .when_some(hint, |column, hint| {
                        column.child(
                            painted.watch(
                                div()
                                    .relative()
                                    .debug_selector(|| "fb1-empty-key-hint".into())
                                    .h(line)
                                    .text_size(hint.size)
                                    .text_color(hint.color)
                                    .whitespace_nowrap()
                                    .child(hint.text.clone()),
                                "hint",
                                hint.text,
                            ),
                        )
                    }),
            )
    }
}
