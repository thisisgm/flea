//! The toolbar button owns pointer capture, its sized mark and its focus plate.
use super::{
    action_label, ChromeView, Inputs, Sizes, ACTIONS, CLOSE, FULLSCREEN, GLYPHS, MAXIMIZE,
    MINIMIZE, MODES, PREVIEW, SIDEBAR,
};
use crate::path::mark::{mark_ink, mark_sized};
use gpui::{
    accesskit::Action, canvas, div, prelude::*, px, AppContext, Context, MouseButton, Pixels,
    Render, SharedString, Window,
};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Labels {
    catalog: Weak<flea::i18n::I18n>,
    words: [SharedString; ACTIONS.len()],
    /// Maximize and Fullscreen name what the next press does, at rest and once toggled.
    window: [[SharedString; 2]; 2],
}

impl Labels {
    pub(super) fn update(&mut self, catalog: &Arc<flea::i18n::I18n>) {
        let identity = Arc::downgrade(catalog);
        if !self.catalog.ptr_eq(&identity) {
            self.catalog = identity;
            self.words = ACTIONS.map(|action| action_label(catalog, action).into());
            self.window = [
                [catalog.tr("window.maximize"), catalog.tr("window.restore")],
                [
                    catalog.tr("window.enter_fullscreen"),
                    catalog.tr("window.exit_fullscreen"),
                ],
            ]
            .map(|pair| pair.map(SharedString::from));
        }
    }

    fn of(&self, index: usize, inputs: &Inputs) -> SharedString {
        let toggled = usize::from(inputs.window_toggled(index));
        match index {
            MAXIMIZE => &self.window[0][toggled],
            FULLSCREEN => &self.window[1][toggled],
            _ => &self.words[index],
        }
        .clone()
    }
}

/// The mark a button draws: the preview and window toggles show their state, every other button its control glyph.
pub(super) fn drawn_glyph(index: usize, inputs: &Inputs) -> &'static str {
    match index {
        PREVIEW if inputs.preview == Some(true) => "preview-on",
        PREVIEW => "preview-off",
        MAXIMIZE if inputs.window_toggled(index) => "window-restore",
        FULLSCREEN if inputs.window_toggled(index) => "window-unfullscreen",
        _ => GLYPHS[index],
    }
}

impl ChromeView {
    pub(super) fn button(
        &self,
        sizes: Sizes,
        index: usize,
        enabled: bool,
        resting: gpui::Hsla,
        foreground: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let frame = self.frame.clone();
        {
            let mut frame = frame.borrow_mut();
            frame.controls[index].visible = true;
            frame.controls[index].reachable = true;
            frame.controls[index].enabled = enabled;
        }
        let live = enabled && self.inputs.usable(index);
        let [before, after] = self.inputs.reach(index, sizes.pad);
        let control = frame.borrow().controls[index];
        let focused = control.focused && live && frame.borrow().active;
        let ink = mark_ink(enabled, focused, resting, foreground);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let colors = crate::controls::Colors::for_theme(theme, theme.background, theme.foreground);
        let paint = crate::controls::button_paint(
            colors,
            flea::ui_logic_file_ops::card::ButtonState {
                focused,
                hovered: control.pointer_over && live,
                pressed: control.pressed,
                ..Default::default()
            },
        );
        let mode = MODES.iter().find(|(slot, _)| *slot == index);
        let mode = mode.map(|(_, mode)| self.inputs.view == *mode);
        // The active view uses icon ink at rest. Only interaction lifts a plate.
        let lifted = live && (focused || control.pointer_over || control.pressed);
        let fill = lifted.then_some(paint.ground);
        let ink = if focused {
            paint.label
        } else if lifted && mode == Some(false) {
            crate::palette::control_ink(paint.ground, ink)
        } else {
            ink
        };
        let plate = || {
            let inset = (sizes.slot - sizes.ring) / 2.;
            // A window mark's plate shares its mark's centre even on the half pixel text size 20 gives them.
            let inset = if index >= MINIMIZE {
                before + inset
            } else {
                inset.round()
            };
            div()
                .absolute()
                .left(px(inset))
                .top(px(((sizes.inner() - sizes.ring) / 2.).round()))
                .size(px(sizes.ring))
                .rounded(px(crate::controls::control_radius(
                    self.inputs.corner,
                    crate::controls::Radius::Standard,
                )))
        };
        let selected = mode
            .or_else(|| (index == PREVIEW).then_some(self.inputs.preview).flatten())
            .or_else(|| (index == SIDEBAR).then_some(self.inputs.sidebar).flatten());
        let label = self.labels.of(index, &self.inputs);
        let tip = (index >= MINIMIZE || index == PREVIEW).then(|| label.clone());
        let tip = tip.filter(|_| live);
        crate::accessibility::button(
            div()
                .id(("chrome-button", index))
                .when_some(tip, |button, tip| {
                    let frame = self.frame.clone();
                    button.tooltip(move |window, cx| {
                        // GPUI hangs a tooltip one pixel under the pointer; the rest of the way clears the toolbar.
                        let button = frame.borrow().controls[index].bounds;
                        let bottom = button.map_or(px(0.), |button| button.bottom());
                        let drop = bottom + px(TIP_GAP - 1.) - window.mouse_position().y;
                        let (words, drop) = (tip.clone(), drop.max(px(0.)));
                        cx.new(|_| ButtonTip { words, drop }).into()
                    })
                }),
            label,
            selected,
            live,
        )
        .w(px(before + sizes.slot + after))
        .pl(px(before))
        .pr(px(after))
        .h(px(sizes.band))
        .flex_none()
        .relative()
        .flex()
        .justify_center()
        // Keep a disabled former focus owner mounted until key navigation rehomes it.
        .when((live && self.inputs.live) || control.focused, |button| {
            button.track_focus(&self.focus[index])
        })
        .when(live, |button| {
            let owner = cx.entity().downgrade();
            button.on_a11y_action(Action::Click, move |_, _, cx| {
                let _ = owner.update(cx, |view, cx| view.activate_button(index, cx));
            })
        })
        .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
        .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
            let mut frame = view.frame.borrow_mut();
            let control = &mut frame.controls[index];
            let was_hovered = control.hovered;
            control.pointer_over = *hovered;
            control.hovered = control.pointer_over && control.enabled && view.inputs.usable(index);
            let down = control.pointer_down && control.hovered && control.enabled;
            if control.pressed != down || control.hovered != was_hovered {
                control.set_pressed(down);
                cx.notify();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                if live && view.inputs.usable(index) {
                    let mut frame = view.frame.borrow_mut();
                    let control = &mut frame.controls[index];
                    control.pointer_down = true;
                    control.press_origin = Some(event.position);
                    control.press_at = Some(cx.background_executor().now());
                    control.set_pressed(true);
                    drop(frame);
                    cx.notify();
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |view, event: &gpui::MouseUpEvent, _, cx| {
                let mut frame = view.frame.borrow_mut();
                let control = &mut frame.controls[index];
                let activate = live
                    && view.inputs.usable(index)
                    && control.pointer_down
                    && super::super::tap::within_threshold(control.press_origin, event.position)
                    && super::super::tap::short_press(
                        control.press_at,
                        cx.background_executor().now(),
                    )
                    && control.pressed
                    && control
                        .bounds
                        .is_some_and(|bounds| bounds.contains(&event.position));
                control.pointer_down = false;
                control.set_pressed(false);
                drop(frame);
                cx.notify();
                if activate {
                    view.activate_button(index, cx);
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |view, _, _, cx| {
                let mut frame = view.frame.borrow_mut();
                let control = &mut frame.controls[index];
                if control.pointer_down {
                    control.pointer_down = false;
                    control.set_pressed(false);
                    cx.notify();
                }
            }),
        )
        .when_some(fill, |button, fill| button.child(plate().bg(fill)))
        .child(
            div()
                .h(px(sizes.inner()))
                .flex()
                .items_center()
                .child(mark_sized(
                    drawn_glyph(index, &self.inputs),
                    sizes.mark,
                    ink,
                    self.frame.clone(),
                    index,
                )),
        )
        .child(
            canvas(
                move |bounds, _, _| frame.borrow_mut().controls[index].bounds = Some(bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    fn activate_button(&self, index: usize, cx: &mut Context<Self>) {
        let control = self.frame.borrow().controls[index];
        if !self.inputs.usable(index) || !control.enabled || !control.reachable {
            return;
        }
        // A saved accessibility action can arrive between an input change and layout.
        let allowed = match index {
            0 => self.inputs.back,
            1 => self.inputs.up,
            3 => self.inputs.view == super::View::Grid && self.inputs.filter,
            4 => self.inputs.view == super::View::Grid && self.inputs.sort,
            PREVIEW => self.inputs.preview.is_some(),
            SIDEBAR | MINIMIZE..=CLOSE => self.inputs.holds(index),
            super::COPY => self.inputs.view != super::View::Dual && !self.path.read(cx).editing(),
            _ => true,
        };
        if allowed {
            cx.emit(ACTIONS[index]);
        }
    }
}

/// The space between a band and the tooltip hanging under it.
pub(crate) const TIP_GAP: f32 = 2.;

/// A toolbar button's name, hung below the whole toolbar so it never covers a mark.
struct ButtonTip {
    words: SharedString,
    drop: Pixels,
}

impl Render for ButtonTip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let plate = tip_plate(self.words.clone(), window, cx);
        div()
            .pt(self.drop)
            .child(plate.debug_selector(|| "chrome-tip".into()))
    }
}

/// A button's name on the surface plate with the muted hairline frame, as the grid's name tip draws it.
pub(crate) fn tip_plate(label: SharedString, window: &Window, cx: &gpui::App) -> gpui::Div {
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    let face = crate::list::Typeface::for_window(window, cx);
    let metrics = crate::list::Metrics::for_typeface(&face);
    div()
        .px(px(metrics.gap))
        .py(px(metrics.edge))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.muted_frame)
        .rounded(px(crate::controls::control_radius(
            crate::compositor::corner(cx),
            crate::controls::Radius::Small,
        )))
        .text_color(theme.foreground)
        .text_size(face.caption)
        .font_family(face.font.family)
        .child(label)
}

#[cfg(test)]
#[path = "button_tests.rs"]
mod tests;
