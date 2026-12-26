//! The strip's buttons: the pin keeps the filter standing through the list's Escape, and the x beside it clears the filter (issue 452).
use super::{
    filter::{Filter, PaneSeam},
    present::StripText,
    strip::{StripState, GAP, HEIGHT, MARK, PAD_X},
    StripView,
};
use crate::{
    accessibility, controls, list::Palette, palette::Theme, path::chrome::tip_plate, state::Shell,
};
use flea::ui_logic_file_ops::card::ButtonState;
use gpui::{
    canvas, div, prelude::*, px, Context, Hsla, IntoElement, Pixels, Render, SharedString,
    TransformationMatrix, Window,
};
use std::{cell::RefCell, rc::Rc};

// The Settings pin's outline; a pinned filter fills the head, so the state never rests on colour alone.
const OPEN: (&str, &[u8]) = (
    "flea-mark:filter-pin",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M9 3h6v6l3 3v2H6v-2l3-3z M12 14v7"/></svg>"#,
);
const HELD: (&str, &[u8]) = (
    "flea-mark:filter-pinned",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M9 3h6v6l3 3v2H6v-2l3-3z M12 14v7"/></svg>"#,
);

const CLEAR: (&str, &[u8]) = (
    "flea-mark:filter-clear",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 6l12 12 M18 6 6 18"/></svg>"#,
);

/// The strip's buttons at one text size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ButtonSizes {
    pub mark: f32,
    pub plate: f32,
    /// The square a press answers on, never under the pointer floor.
    pub hit: f32,
    /// From one mark to the next, a pixel more than the hit boxes need to stay apart.
    pub step: f32,
}

impl ButtonSizes {
    pub(super) fn at(scale: f32) -> Self {
        let mark = (MARK * scale).round();
        // The plate stays inside the gap to its neighbour and clear of the field's own frame.
        let plate = mark + (GAP * scale).floor() - 1.;
        let hit = plate.max(controls::HIT_MIN);
        let step = ((MARK + GAP) * scale).max(hit + 1.);
        Self {
            mark,
            plate,
            hit,
            step,
        }
    }
}

/// What a press does to its pane's strip.
#[derive(Clone, Copy)]
enum Press {
    Filter(fn(&mut Filter, &mut dyn PaneSeam)),
    JumpClear,
}

/// Which of the strip's words name a button.
type Words = fn(&StripText) -> Option<SharedString>;

/// The space between the strip's edge and a button's tooltip.
const TIP_GAP: f32 = 2.;

struct Spec {
    id: &'static str,
    /// Marks between this one and the trailing edge.
    place: f32,
    glyph: (&'static str, &'static [u8]),
    words: Words,
    held: bool,
    enabled: bool,
    press: Press,
}

fn mark((key, data): (&'static str, &'static [u8]), side: f32, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let _ = window.paint_svg(
                bounds,
                SharedString::new_static(key),
                Some(data),
                TransformationMatrix::unit(),
                ink,
                cx,
            );
        },
    )
    .size(px(side))
    .flex_none()
}

impl StripView {
    pub(super) fn buttons(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<gpui::Stateful<gpui::Div>>> {
        let text = self.state.borrow().text.clone();
        if let Some(pin) = text.pin.as_ref() {
            let pin_spec = Spec {
                id: "filter-pin",
                place: 1.,
                glyph: if pin.pinned { HELD } else { OPEN },
                words: |t| t.pin.as_ref().map(|pin| pin.label.clone()),
                held: pin.pinned,
                enabled: pin.enabled,
                press: Press::Filter(|filter, pane| filter.toggle_pin(pane)),
            };
            let clear_spec = Spec {
                id: "filter-clear",
                place: 0.,
                glyph: CLEAR,
                words: |t| t.pin.as_ref().map(|pin| pin.clear.clone()),
                held: false,
                enabled: true,
                press: Press::Filter(|filter, pane| filter.close(pane)),
            };
            return Some(vec![
                self.button(&text, pin_spec, window, cx)?,
                self.button(&text, clear_spec, window, cx)?,
            ]);
        }
        if text.jump_clear.is_some() {
            let clear_spec = Spec {
                id: "jump-clear",
                place: 0.,
                glyph: CLEAR,
                words: |t| t.jump_clear.clone(),
                held: false,
                enabled: true,
                press: Press::JumpClear,
            };
            return Some(vec![self.button(&text, clear_spec, window, cx)?]);
        }
        None
    }

    fn button(
        &self,
        text: &StripText,
        spec: Spec,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<gpui::Div>> {
        let owner = self.owner.as_ref()?;
        let (shell, side) = (owner.shell.clone(), owner.side);
        let height = self.state.borrow().height();
        let scale = height / HEIGHT;
        let sizes = ButtonSizes::at(scale);
        let right = PAD_X * scale + spec.place * sizes.step - (sizes.hit - sizes.mark) / 2.;
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = Palette::inherited(&window.text_style(), theme);
        let paint = controls::button_paint(
            palette.controls,
            ButtonState {
                primary: spec.held,
                ..Default::default()
            },
        );
        let ink = if spec.held {
            paint.label
        } else {
            crate::path::mark::resting_ink(spec.enabled, false, &palette)
        };
        let corner =
            controls::control_radius(crate::compositor::corner(cx), controls::Radius::Small);
        let id = spec.id;
        let button = accessibility::button(
            div().id(id).debug_selector(move || id.into()),
            (spec.words)(text)?,
            None,
            spec.enabled,
        )
        .absolute()
        .top(px(((height - sizes.hit) / 2.).floor()))
        .right(px(right))
        .size(px(sizes.hit))
        .flex()
        .items_center()
        .justify_center();
        // The hit box can outgrow the plate at a small text size, so it lights the plate rather than itself.
        let plate = div()
            .id("plate")
            .size(px(sizes.plate))
            .flex_none()
            .rounded(px(corner))
            .flex()
            .items_center()
            .justify_center()
            .child(mark(spec.glyph, sizes.mark, ink));
        if !spec.enabled {
            return Some(button.child(plate));
        }
        let secondary = palette.controls.secondary;
        let [hover, press] = if spec.held {
            let [_, hover, press] = palette.controls.primary_tint;
            [hover, press]
        } else {
            [secondary[1], secondary[2]]
        };
        let plate = plate
            .when(spec.held, |plate| {
                plate.bg(palette.controls.primary_tint[0])
            })
            .group_hover(id, move |style| style.bg(hover))
            .group_active(id, move |style| style.bg(press));
        let (strip, words, press) = (Rc::clone(&self.state), spec.words, spec.press);
        Some(
            button
                .group(id)
                .child(plate)
                .tooltip(move |window, cx| {
                    let strip = Rc::clone(&strip);
                    // GPUI hangs a tooltip one pixel under the pointer, so the rest of the way down is this one's own.
                    let bottom = strip
                        .borrow()
                        .laid
                        .map_or(px(0.), |laid| laid.rule.bottom());
                    let drop = bottom + px(TIP_GAP - 1.) - window.mouse_position().y;
                    let drop = drop.max(px(0.));
                    cx.new(|_| StripTip { strip, words, drop }).into()
                })
                // The press redraws this strip through the shell, so it must not hold the strip's own lease.
                .on_click(move |_, window, cx| {
                    let _ = shell.update(cx, |shell, cx| {
                        shell.filter_pressed(side, press, window, cx);
                    });
                }),
        )
    }
}

/// A button's tooltip, under the strip; it reads the words each frame, so a press never leaves the old ones up.
struct StripTip {
    strip: Rc<RefCell<StripState>>,
    words: Words,
    drop: Pixels,
}

impl Render for StripTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strip = self.strip.borrow();
        let label = (self.words)(&strip.text);
        div().pt(self.drop).children(label.map(|label| {
            let named = label.clone();
            tip_plate(label, window, cx).debug_selector(move || format!("filter-tip {named}"))
        }))
    }
}

impl Shell {
    /// A strip button changes its own pane's filter and hands that pane's list the keyboard.
    fn filter_pressed(
        &mut self,
        side: usize,
        press: Press,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match press {
            Press::JumpClear => self.jump_clear_pressed(side, window, cx),
            Press::Filter(press) => {
                if self.input_blocked(cx) {
                    return;
                }
                let Some(host) = self.panes[side].as_mut() else {
                    return;
                };
                host.filter.enter_after = None;
                self.filter_update(
                    side,
                    |filter, pane| {
                        press(filter, pane);
                        None
                    },
                    cx,
                );
                self.focus_pane(side, cx);
                window.focus(&self.focus, cx);
            }
        }
    }
}
