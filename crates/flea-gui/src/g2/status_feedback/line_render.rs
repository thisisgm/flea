//! The footer notice shares its lane with the Jobs and Undo controls.
use super::{bump, busy, Ink, MessageLine};
use crate::list::{Palette, Typeface};
use flea::ui_logic_status_feedback::status::SEP;
use gpui::{div, prelude::*, px, Context, IntoElement, Render, SharedString, Window};
use unicode_segmentation::UnicodeSegmentation;

const ELLIPSIS: &str = "\u{2026}";

struct NoticeParts<'a> {
    primary: Option<&'a SharedString>,
    hint: Option<&'a SharedString>,
    extra: Option<&'a SharedString>,
    end_ellipsis: bool,
}

impl NoticeParts<'_> {
    fn has_text(&self) -> bool {
        self.primary.is_some() || self.hint.is_some() || self.extra.is_some()
    }
}

impl MessageLine {
    pub(crate) fn set_jobs_room(&mut self, room: f32) {
        self.jobs_room = Some(room);
    }

    /// Reserve space across all notices so a receipt cannot move the Jobs control.
    pub(crate) fn jobs_min_room(&self, typeface: &Typeface, window: &Window) -> Option<f32> {
        let jobs = self.jobs_label()?;
        let undo = self.messages.undo_hint(&self.catalog);
        let width = |text: &str| caption_width(text, typeface, window);
        let dot = width(SEP);
        let undo_width = if undo.is_empty() {
            0.
        } else {
            width(&undo) + dot
        };
        Some(width(jobs) + dot + undo_width + 5. * f32::from(typeface.caption))
    }

    fn notice_parts(&self, width: &impl Fn(&str) -> f32) -> NoticeParts<'_> {
        let drawn = &self.drawn;
        let mut parts = NoticeParts {
            primary: nonempty(&drawn.primary),
            hint: nonempty(&drawn.hint),
            extra: nonempty(&drawn.extra),
            end_ellipsis: false,
        };
        let Some((room, jobs)) = self.jobs_room.zip(self.jobs_label()) else {
            return parts;
        };
        let dot = width(SEP);
        let undo = if drawn.undo.is_empty() {
            0.
        } else {
            width(&drawn.undo) + dot
        };
        let busy = if drawn.busy {
            crate::feedback::spinner::OMI_GRID_PX + crate::feedback::spinner::GAP
        } else {
            0.
        };
        // The Jobs plate borrows padding from the separator and disk gutter.
        let room = room - width(jobs) - dot - undo - busy;
        let full = width(&drawn.primary);
        let prefix = drawn.primary.split_whitespace().next().unwrap_or_default();
        let ellipsis = width(ELLIPSIS);
        let minimum = drawn
            .primary
            .graphemes(true)
            .next()
            .map_or(0., |first| full.min(width(first) + ellipsis));
        let preferred =
            full.min((width(prefix) + ellipsis).max(5. * f32::from(self.typeface.caption)));
        // Keep a short notice intact before spending room on keyboard advice.
        let hint = width(&drawn.hint);
        let hint_floor = full
            .min(10. * f32::from(self.typeface.caption))
            .max(preferred);
        parts.hint = parts.hint.filter(|_| room >= hint + hint_floor);
        let room = room - parts.hint.map_or(0., |_| hint);
        let extra = width(&drawn.extra).min(width(&format!("{SEP}{ELLIPSIS}")));
        parts.extra = parts.extra.filter(|_| room >= extra + preferred);
        let room = room - parts.extra.map_or(0., |_| extra);
        parts.primary = parts.primary.filter(|_| room >= minimum);
        // Keep the operation at the start when there is little room for a middle elision.
        parts.end_ellipsis = room < 2. * (width(prefix) + ellipsis);
        parts
    }
}

fn nonempty(text: &SharedString) -> Option<&SharedString> {
    (!text.is_empty()).then_some(text)
}

fn caption_width(text: &str, typeface: &Typeface, window: &Window) -> f32 {
    super::super::caption::measure(
        text.to_owned().into(),
        typeface.font.clone(),
        typeface.caption,
        px(0.),
        window,
    )
    .ceil()
}

impl Render for MessageLine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.typeface = Typeface::for_window(window, cx);
        bump(&self.counters.renders);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = Palette::inherited(&window.text_style(), theme);
        let ink = Ink::on_surface(&palette);
        self.spinner.show(self.drawn.busy, palette.accent_frame);
        let drawn = &self.drawn;
        self.painted.clear();
        let text = |name, value: SharedString, color| {
            self.painted.watch(
                div()
                    .relative()
                    .font_family(self.typeface.font.family.clone())
                    .text_size(self.typeface.caption)
                    .text_color(color)
                    .whitespace_nowrap()
                    .child(value.clone()),
                name,
                value,
            )
        };
        let width = |text: &str| caption_width(text, &self.typeface, window);
        let undo = self.undo.clone();
        let jobs = self.jobs_control(&palette, crate::compositor::corner(cx), ink, text);
        let with_jobs = jobs.is_some();
        let parts = self.notice_parts(&width);
        let beside = parts.has_text() || !drawn.undo.is_empty();
        let dot = |name| {
            text(name, "·".into(), ink.muted)
                .w(px(width(SEP)))
                .flex_none()
                .text_center()
        };
        let spoken = if drawn.announce {
            crate::accessibility::join_parts([
                drawn.primary.as_ref(),
                drawn.hint.as_ref(),
                drawn.undo.as_ref(),
                drawn.detail.as_ref(),
            ])
        } else {
            String::new()
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .min_w_0()
            .overflow_hidden()
            .child(crate::accessibility::announcement(
                "fb1-live",
                spoken,
                drawn.error,
            ))
            .when(drawn.busy, |row| {
                row.child(busy::element(self.spinner.clone()))
            })
            .when_some(parts.primary, |row, primary| {
                row.child(
                    text(
                        "primary",
                        primary.clone(),
                        if drawn.error {
                            ink.error
                        } else {
                            ink.foreground
                        },
                    )
                    .flex_shrink(1.)
                    .min_w_0()
                    .overflow_hidden()
                    .map(|primary| {
                        if parts.end_ellipsis {
                            primary.text_ellipsis()
                        } else {
                            primary.text_ellipsis_middle()
                        }
                    }),
                )
            })
            .when_some(parts.hint, |row, hint| {
                row.child(text("hint", hint.clone(), ink.muted).flex_none())
            })
            .when_some(parts.extra, |row, extra| {
                // StatusBar.qml: the rest gives way before the notice does, down to " · …", and never draws past its own width.
                let whole = width(extra);
                row.child(
                    text("extra", extra.clone(), ink.muted)
                        .flex_1()
                        .min_w(px(width(&format!("{SEP}{ELLIPSIS}")).min(whole)))
                        .max_w(px(whole))
                        .overflow_hidden()
                        .text_ellipsis(),
                )
            })
            .when(!drawn.undo.is_empty(), |row| {
                row.when(!with_jobs || parts.has_text(), |row| {
                    row.child(dot("undo-dot"))
                })
                .child(
                    crate::accessibility::button(
                        text("undo", drawn.undo.clone(), ink.muted)
                            .id("fb1-undo")
                            .debug_selector(|| "fb1-undo".into()),
                        drawn.undo.clone(),
                        None,
                        true,
                    )
                    .flex_none()
                    .map(|button| crate::controls::toolbar(button, palette.controls))
                    .on_click(move |_, window, cx| {
                        if let Some(undo) = &undo {
                            undo(window, cx);
                        }
                    }),
                )
            })
            // Last, so a hint or Undo never moves the count from under the pointer.
            .when(with_jobs && beside, |row| row.child(dot("jobs-dot")))
            .children(jobs)
    }
}
