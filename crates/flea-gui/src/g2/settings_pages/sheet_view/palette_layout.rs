//! A single set of dimensions and row inks for the palette card and its scroll viewport.
use super::{fit, Ink, SheetView, CLAMP, PAD};
use crate::g2::settings_pages::geometry::Scale;
use crate::palette::{color, on_ground};
use gpui::{Hsla, Window};

pub(super) fn palette_rows(ink: &Ink) -> [Ink; 3] {
    [(0., 1.), (0.065, 1.22), (0.15, 1.42)]
        .map(|(tint, separation)| palette_row(ink, tint, separation))
}

fn palette_row(ink: &Ink, tint: f32, separation: f64) -> Ink {
    let surface = on_ground(
        ink.surface.blend(ink.accent.opacity(tint)),
        color(ink.surface).quantized(),
        separation,
    );
    let ground = color(surface).quantized();
    let foreground = on_ground(ink.foreground, ground, 7.1);
    Ink {
        surface,
        foreground,
        muted: on_ground(ink.muted, ground, 5.6),
        controls: crate::controls::Colors {
            disabled_ink: on_ground(ink.controls.disabled_ink, ground, 4.65),
            focus: on_ground(ink.controls.focus, ground, 3.15),
            ..ink.controls
        },
        ..*ink
    }
}

pub(super) fn match_wash(surface: Hsla, accent: Hsla) -> Hsla {
    on_ground(
        surface.blend(accent.opacity(0.22)),
        color(surface).quantized(),
        1.38,
    )
}

pub(super) struct KeycapInk {
    pub(super) fill: Hsla,
    pub(super) border: Hsla,
    pub(super) text: Hsla,
    pub(super) wash: Hsla,
}

pub(super) fn keycap_ink(ink: &Ink, disabled: bool, matched: bool) -> KeycapInk {
    let (tint, text) = if disabled {
        (0.03, ink.controls.disabled_ink)
    } else if matched {
        (0.06, ink.foreground)
    } else {
        (0.06, ink.muted)
    };
    let fill = ink.surface.blend(ink.foreground.opacity(tint));
    let ground = color(fill).quantized();
    let border = on_ground(ink.muted_frame, color(ink.surface).quantized(), 3.15);
    KeycapInk {
        fill,
        border: on_ground(border, ground, 3.15),
        text: on_ground(text, ground, if disabled { 4.65 } else { 5.6 }),
        wash: match_wash(fill, ink.accent),
    }
}

const WIDTH: f32 = 540.;
const MAX_HEIGHT: f32 = 460.;
pub(super) const TOP_PAD: f32 = 12.;
pub(super) const BOTTOM_PAD: f32 = 10.;
pub(super) const STACK: f32 = 8.;
// The card's 1px frame supplies the first pixel of the shared 16px grid.
pub(super) const INSET: f32 = PAD - 1.;

pub(super) struct Layout {
    pub card: (f32, f32, f32, f32),
    pub body: f32,
    pub content: f32,
    pub scroll_limit: f32,
    pub selected: Option<(f32, f32)>,
    pub title: f32,
    pub row: f32,
    pub heading_scale: f32,
    pub field: Scale,
}

impl SheetView {
    pub(super) fn palette_layout(&self, window: &Window) -> Layout {
        let viewport = self.room(window);
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let caption = f32::from(self.typeface.caption);
        let heading_scale = fit::text_scale(&self.typeface).max(1.);
        let growth = heading_scale - 1.;
        let field = Scale::at(&self.typeface);
        let title = (caption + 8.).max(20.);
        let row = (caption + 16.).max(32.);
        let chrome = 2. + TOP_PAD + BOTTOM_PAD + title + 1. + field.search_height() + 3. * STACK;
        let card_w = (WIDTH + 100. * growth)
            .round()
            .min(width - 2. * CLAMP)
            .max(0.);
        // Keep the search field at one height as the result set changes.
        let top = (height * 0.12)
            .round()
            .clamp(CLAMP, (height - CLAMP - chrome - row).max(CLAMP));
        let limit = ((MAX_HEIGHT * (1. + growth)).round()).min(height - top - CLAMP);
        let available = (limit - chrome).max(0.);
        let mut content = 0.;
        let mut selected = None;
        for index in 0..self.sheet.ranked.len() {
            let start = content;
            if self.sheet.palette_head(index).is_some() {
                content += row;
            }
            content += row;
            if index == self.sheet.cursor {
                selected = Some((start, content));
            }
        }
        let content = content.max(row);
        // Use whole slots whenever one fits, including when a category scrolls out of view.
        let body = ((available / row).floor().max(1.) * row)
            .min(available)
            .min(content);
        let selected = selected.map(|(start, end)| (start.max(end - body.max(row)), end));
        let card_h = (chrome + body).min(limit).max(0.);
        Layout {
            card: (((width - card_w) / 2.).round(), top, card_w, card_h),
            body,
            content,
            scroll_limit: (content - body).max(0.),
            selected,
            title,
            row,
            heading_scale,
            field,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::palette_layout_tests::{get, mounted, palette, query, test_app};
    use super::super::Request;
    use crate::g2::settings_pages::scroll_tests::{draw, send, stroke};
    use flea::ui_logic_settings_pages::sheet::Decision;
    use gpui::{point, px, KeyDownEvent, Keystroke, ScrollDelta, TouchPhase};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn palette_sort_uses_sentence_case_without_relabeling_the_menu() {
        let sheet = palette();
        let sort = sheet
            .ranked
            .iter()
            .find(|row| row.action == "sort")
            .unwrap();
        assert_eq!(sort.label.resolve(&sheet.catalog), "Sort by");
        assert_eq!(sheet.catalog.tr("menu.row.sort"), "Sort By");
    }

    #[test]
    fn palette_scroll_keyboard_pages_start_at_the_search_inset() {
        for (height, base, first, end) in [
            (
                720.,
                14,
                "palette-action-carry",
                "palette-action-sortCreated",
            ),
            (
                510.,
                20,
                "palette-action-windowNew",
                "palette-action-sortKind",
            ),
        ] {
            let mut app = test_app();
            let (view, mut cx) = mounted(&mut app, palette(), 560., height, base);
            let start = get(&mut cx, "palette-search").bottom() + px(8.);
            cx.simulate_keystrokes("pagedown down");
            draw(&mut cx);
            assert!(
                (get(&mut cx, first).top() - start).abs() <= px(1.),
                "base {base}"
            );

            query(&view, &mut cx, "");
            cx.simulate_keystrokes("pageup up");
            draw(&mut cx);
            assert!(
                (get(&mut cx, end).top() - start).abs() <= px(1.),
                "base {base}"
            );
        }
    }

    #[test]
    fn palette_scroll_small_reverse_stroke_keeps_the_selected_row_painted() {
        for (height, base) in [(720., 14), (510., 20)] {
            let mut app = test_app();
            let (view, mut cx) = mounted(&mut app, palette(), 560., height, base);
            cx.simulate_keystrokes("pagedown down");
            draw(&mut cx);
            let (body, selected, cursor) = view.read_with(&cx, |view, _| {
                (
                    view.probe.bounds("body").unwrap(),
                    view.probe.bounds("palette-selected").unwrap(),
                    view.sheet.cursor,
                )
            });
            stroke(&mut cx, body.center(), &[3.]);
            draw(&mut cx);
            view.read_with(&cx, |view, _| {
                let painted = view
                    .probe
                    .bounds("palette-selected")
                    .expect("selected row still painted");
                assert_eq!(view.sheet.cursor, cursor);
                assert_eq!(painted.top() - selected.top(), px(2.5));
                assert!(painted.top() < body.bottom() && painted.bottom() > body.bottom());
                assert_eq!(view.probe.bounds("palette-selected:mask"), Some(body));
            });
        }
    }

    fn enter_after_wheel(base: u32, height: f32, delta: ScrollDelta) -> (bool, f32) {
        let mut app = test_app();
        let (view, mut cx) = mounted(&mut app, palette(), 560., height, base);
        let closed = Rc::new(Cell::new(false));
        let _subscription = cx.update(|_, cx| {
            let closed = Rc::clone(&closed);
            cx.subscribe(&view, move |_, request, _| {
                if *request == Request::Close {
                    closed.set(true);
                }
            })
        });
        cx.simulate_keystrokes("pagedown down");
        draw(&mut cx);
        let (body, cursor) = view.read_with(&cx, |view, _| {
            let cursor = view.sheet.cursor;
            let row = &view.sheet.ranked[cursor];
            assert_eq!(row.action, "focusPrevious");
            assert!(!row.disabled);
            (view.probe.bounds("body").unwrap(), cursor)
        });
        let decision = Decision::Action {
            action: "focusPrevious".into(),
        };
        send(&mut cx, body.center(), delta, TouchPhase::Moved);
        draw(&mut cx);
        let visible = view.read_with(&cx, |view, _| {
            let row = view.probe.bounds("palette-selected");
            row.map_or(px(0.), |row| body.bottom() - row.top())
        });
        cx.simulate_keystrokes("enter");
        draw(&mut cx);
        let first = view.read_with(&cx, |view, _| view.sheet.decided.clone());
        if first.is_some() {
            assert_eq!(first, Some(decision));
            assert!(closed.get());
        } else {
            assert!(!closed.get());
            view.read_with(&cx, |view, _| {
                let row = view.probe.bounds("palette-selected").expect("revealed row");
                assert_eq!(view.sheet.cursor, cursor);
                assert!(row.top() >= body.top() && row.bottom() <= body.bottom());
            });
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse("enter").unwrap(),
                is_held: true,
                prefer_character_input: false,
            });
            assert!(!closed.get());
            view.read_with(&cx, |view, _| assert_eq!(view.sheet.decided, None));
            cx.simulate_keystrokes("enter");
            assert!(closed.get());
            view.read_with(&cx, |view, _| {
                assert_eq!(view.sheet.decided, Some(decision));
            });
        }
        (first.is_some(), f32::from(visible))
    }

    #[test]
    fn palette_scroll_enter_reveals_hidden_selections() {
        let results = [(14, 720.), (20, 510.)].map(|(base, height)| {
            [
                ScrollDelta::Lines(point(0., 1.)),
                ScrollDelta::Pixels(point(px(0.), px(40.))),
                ScrollDelta::Pixels(point(px(0.), px(36.))),
            ]
            .map(|delta| enter_after_wheel(base, height, delta))
        });
        assert_eq!(
            results,
            [
                [(false, 0.), (false, 0.), (false, 2.)],
                [(false, 0.), (false, 0.), (false, 3.)],
            ]
        );
    }

    #[test]
    fn palette_scroll_enter_activates_after_a_readable_reverse_stroke() {
        let results = [(14, 720.), (20, 510.)].map(|(base, height)| {
            enter_after_wheel(base, height, ScrollDelta::Pixels(point(px(0.), px(3.))))
        });
        assert_eq!(results, [(true, 29.5), (true, 30.5)]);
    }
}
