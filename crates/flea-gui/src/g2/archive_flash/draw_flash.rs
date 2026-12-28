//! The flash pane's own draw pass: the strip, the IMAGE, DRIVES and FLASH sections and the running bar.
use super::cards::*;
use super::draw::StandIn;
use super::draw_flash_rows::RowInk;
use super::flash::{PressAnim, StepMark, View, SEL_EMPTY_MARK, SEL_STEP_BAR, SEL_STEP_BYTE};
use crate::g2::open_with_properties::shell::glyph;
use crate::list::{Palette, Typeface};
use flea::i18n::I18n;
use gpui::{
    div, prelude::*, px, relative, AnyElement, App, ClickEvent, Hsla, MouseButton, MouseDownEvent,
    MouseUpEvent, Window,
};
use std::rc::Rc;

/// A left-release tap: the entity-free closure the host builds with `cx.listener`.
pub type ClickTap = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// The step action's hover: the entity-free closure the host builds with `cx.listener`.
pub type HoverTap = Rc<dyn Fn(&bool, &mut Window, &mut App)>;
/// The step action's press: the entity-free closure the host builds with `cx.listener`.
pub type DownTap = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
/// The step action's release and fire: the release clears, then fires where the press began on the action.
pub type UpTap = Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>;
/// A release inside the action fires the step where a click used to, so GPUI keeps no pending down.
pub type StepTap = Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>;
/// Cancel a pointer gesture without turning cancellation into an activating release.
pub type CancelTap = Rc<dyn Fn(&mut Window, &mut App)>;
/// Which step action last painted and where, for flashControlCentre.
pub type ActionProbe =
    Rc<std::cell::Cell<Option<(super::flash::StepAction, gpui::Bounds<gpui::Pixels>)>>>;

/// The pointer entries op2 installs itself: the image tap, one tap per drive row, and the step action's own hover, press and tap.
#[derive(Clone, Default)]
pub struct FlashTaps {
    pub image: Option<ClickTap>,
    pub drives: Vec<ClickTap>,
    pub step: Option<StepTap>,
    pub hover: Option<HoverTap>,
    pub down: Option<DownTap>,
    pub up: Option<UpTap>,
    pub cancel: Option<CancelTap>,
    pub action_probe: Option<ActionProbe>,
}

/// The flash view's per-frame inputs: the model view, the press clock and the window it measures with.
pub struct FlashFrame<'a> {
    pub view: &'a View,
    pub i18n: &'a I18n,
    pub palette: &'a Palette,
    /// The pane strip's ground, Theme::chrome as the path bar draws it.
    pub chrome: Hsla,
    pub typeface: &'a Typeface,
    pub radius: f32,
    /// Dual narrows the mark column, so the rows line up with the pane beside them.
    pub dual: bool,
    pub taps: &'a FlashTaps,
    pub press: &'a PressAnim,
    pub window: &'a mut Window,
    pub cx: &'a App,
}

impl StandIn {
    /// The running bar with its byte line under the name column: half a caption thick on a two-tone track.
    fn bar(&self, draw: &Draw, view: &View) -> AnyElement {
        let t = draw.t;
        let step = &view.step;
        let share = step.share.clamp(0.0, 1.0) as f32;
        let (remaining, played) = crate::palette::controls::track(t.surface, t.accent_frame);
        let mut bytes = div().flex().items_center();
        for (text, figure) in &step.byte {
            bytes = bytes.child(
                draw.text(CAPTION)
                    .text_color(if *figure { t.fg } else { t.muted })
                    .child(text.clone()),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(draw.px(BAR_GAP))
            .pl(px(draw.metrics.label_x()))
            .pr(px(draw.metrics.pad))
            .child(
                div()
                    .debug_selector(|| SEL_STEP_BAR.into())
                    .w_full()
                    .h(draw.px(BAR_HEIGHT))
                    .bg(remaining)
                    .child(div().w(relative(share)).h_full().bg(played)),
            )
            .child(bytes.debug_selector(|| SEL_STEP_BYTE.into()))
            .into_any_element()
    }

    /// The flash view as the pane that covers its slot: its strip over the IMAGE, DRIVES and FLASH sections.
    pub fn present_flash(&self, p: FlashFrame) -> AnyElement {
        let FlashFrame {
            view,
            i18n,
            palette,
            chrome,
            typeface,
            radius,
            dual,
            taps,
            press,
            window,
            cx,
        } = p;
        use crate::window::glass::producers::{self, Producer};
        let palette = palette.mark_inks(window, cx);
        let s = f32::from(typeface.body) / BOARD_BODY;
        let draw = Draw {
            language: i18n.language(),
            t: Tokens::of(&palette),
            s,
            metrics: crate::list::Metrics::for_typeface(typeface).for_dual(dual, typeface.body),
            typeface,
            hover: false,
            r: radius,
            press: None,
        };
        let t = draw.t;
        // The rows sit on the pane's surface, so the selection resolves against it once per frame.
        let selection = palette.selection.for_window(t.surface, window, cx);
        let ink = RowInk::of(&palette, chrome, selection);
        let step = &view.step;
        let side = draw.metrics.mark;
        let mark = match step.mark {
            StepMark::Alert => glyph(Glyph::Alert, side, t.error).into_any_element(),
            StepMark::Spinner => div().size(px(side)).flex_none().into_any_element(),
            StepMark::Check => glyph(Glyph::Check, side, t.fg).into_any_element(),
            StepMark::Cross => glyph(Glyph::Cross, side, t.muted).into_any_element(),
        };
        let mut body = div()
            .flex_1()
            .relative()
            .flex()
            .flex_col()
            .child(producers::backdrop(Producer::Listing, t.surface))
            .child(self.title(&draw, ink.caption, &i18n.tr("archive.flash.image"), 0))
            .child(self.image_row(&draw, ink, &view.image, view.focused, taps))
            .child(self.title(&draw, ink.caption, &i18n.tr("archive.flash.drives"), 1));
        for (at, row) in view.drives.iter().enumerate() {
            body = body.child(self.drive_row(&draw, ink, at, row, view.focused, taps));
        }
        if view.drives_ready && view.drives.is_empty() {
            body = body.child(
                self.plate(&draw, false, view.focused)
                    .debug_selector(|| SEL_EMPTY_MARK.into())
                    .text_color(ink.caption)
                    .children(self.name(
                        &draw,
                        Glyph::Drive,
                        t.muted_frame,
                        &i18n.tr("archive.flash.no_drives"),
                    )),
            );
        }
        let action = self.action(
            &draw,
            super::draw_step::ActionIn {
                view,
                i18n,
                taps,
                press,
            },
        );
        let line_ink = if step.resting {
            t.controls.disabled_ink
        } else if step.mark == StepMark::Alert && !step.running {
            t.error
        } else {
            t.fg
        };
        let mut step_row = self
            .dimmed_plate(
                &draw,
                step.cursor && !(view.focused && Self::action_available(step, step.step_action())),
                view.focused,
                step.resting,
            )
            .debug_selector(|| "op2-flash-step".into())
            .h(draw.px(STEP_ROW))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .text_color(line_ink)
                    .child(self.mark_slot(&draw).child(mark))
                    .child(
                        div()
                            .debug_selector(|| "op2-flash-step-line".into())
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(step.line.clone()),
                    ),
            );
        if let Some(action) = action {
            step_row = step_row.child(
                div()
                    .debug_selector(|| "op2-flash-step-action".into())
                    .ml(px(draw.metrics.gap))
                    .flex_none()
                    .child(action),
            );
        }
        body = body
            .child(self.title(&draw, ink.caption, &i18n.tr("archive.flash.step"), 2))
            .child(step_row);
        if step.show_bar() {
            body = body.child(self.bar(&draw, view));
        }
        if !step.hint.is_empty() {
            body = body.child(self.hint(&draw, ink.caption, &step.hint));
        }
        let mut root = div()
            .debug_selector(|| format!("op2-radius-{}", draw.r))
            .size_full();
        if let Some(up) = &taps.up {
            let up = up.clone();
            root =
                root.on_mouse_up_out(MouseButton::Left, move |ev, window, cx| up(ev, window, cx));
        }
        root.child(
            div()
                .debug_selector(|| "op2-flash".into())
                .size_full()
                .flex()
                .flex_col()
                .font_family(draw.typeface.font.family.clone())
                .text_size(draw.px(BOARD_BODY))
                .line_height(relative(1.2))
                // One pane's toolbar already names the page; Dual's carries no path, so each side names its own.
                .when(dual, |page| page.child(self.strip(&draw, ink, &view.title)))
                .child(body),
        )
        .into_any_element()
    }
}
