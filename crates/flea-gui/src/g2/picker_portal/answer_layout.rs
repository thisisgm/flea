//! Measure the same controls the picker draws, using the active face and locale.
use super::answers::shaped_width;
use super::filename::WIDTH as FIELD;
use super::size::Size;
use super::view::{GAP, SIDE};
use super::Picker;
use crate::g2::status_feedback::caption;
use crate::list::Typeface;
use gpui::{div, prelude::*, px, Context, Div, Font, Hsla, Pixels, Window};

pub(super) const FILTER_WIDTH: f32 = flea::ui_logic_context_menus::fit::MENU_W;
const ICON: f32 = 16.;
const ICON_GAP: f32 = 6.;
// Two row gaps and a spacer separate New Folder from Save As on the picker-save board.
pub(super) const SPACER: f32 = 6.;

#[derive(Default)]
pub(super) struct Layout {
    pub icon: f32,
    pub icon_gap: f32,
    pub filter_above: bool,
    pub leading_above: bool,
}

/// One wrapped line of the save status, GPUI's golden line box on whole pixels.
fn save_line_height(size: Size) -> f32 {
    (size.caption * 1.618).round()
}

/// PickerSave.qml's status line, above Cancel and the answer, in the error ink.
pub(super) fn save_line(line: String, ink: Hsla, surface: Hsla, rule: Hsla, size: Size) -> Div {
    div()
        .debug_selector(|| "picker-save-line".into())
        .flex_none()
        .px(size.px(SIDE))
        .pt(size.px(GAP))
        .bg(surface)
        .border_t_1()
        .border_color(rule)
        .text_size(px(size.caption))
        .line_height(px(save_line_height(size)))
        .text_color(ink)
        .child(line)
}

impl Picker {
    pub(super) fn answer_layout(&self, window: &Window, font: &Font, size: Size) -> Layout {
        if self.labels.new_folder.is_none()
            && self.browse.filename.is_none()
            && self.req.filters.is_empty()
        {
            return Layout::default();
        }
        let gap = size.len(GAP);
        let catalog = &self.locale.catalog;
        // The icon and the button share parity so centering lands on a whole pixel.
        let icon =
            size.len(ICON) + (f32::from(size.button_height()) - size.len(ICON)).rem_euclid(2.);
        let icon_gap = size.len(ICON_GAP);
        let button = |text| {
            (shaped_width(window, font, text, size.body).ceil()
                + 2. * size.len(crate::controls::BUTTON_PAD))
            .max(crate::controls::HIT_MIN)
        };
        let mut leading = self
            .labels
            .new_folder
            .clone()
            .map_or(0., |text| button(text) + icon + icon_gap);
        if self.browse.filename.is_some() {
            let label = caption::measure(
                catalog.tr("picker.browser.save_as").to_uppercase().into(),
                font.clone(),
                px(size.caption),
                px(caption::tracking_for(catalog.language())),
                window,
            );
            leading += 2. * gap + size.len(SPACER) + label.ceil() + gap + FIELD;
        }
        let width = f32::from(window.viewport_size().width) - 2. * size.len(SIDE);
        let room =
            width - button(self.labels.cancel.clone()) - button(self.answer_label()) - 2. * gap;
        let leading_above = leading > 0. && leading > room;
        let filter_room = if leading_above { width } else { room };
        let trigger = FILTER_WIDTH + if leading > 0. { gap } else { 0. };
        let filter_above = !self.req.filters.is_empty() && leading + trigger > filter_room;
        Layout {
            icon,
            icon_gap,
            filter_above,
            leading_above,
        }
    }

    /// The path's popup opens over the listing, so it stops above every band drawn under the body this frame.
    pub(super) fn clear_path_popup(
        &self,
        layout: &Layout,
        save_status: Option<&str>,
        row: Pixels,
        face: &Typeface,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.browse.path.read(cx).path();
        if !(path.read(cx).editing() && path.read(cx).jump.shown()) {
            return;
        }
        let size = Size::of(window, cx);
        let rows = 1 + u8::from(layout.filter_above) + u8::from(layout.leading_above);
        let save = save_status.map_or(0., |line| {
            let run = gpui::TextRun {
                len: line.len(),
                font: face.font.clone(),
                color: Default::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let width = window.viewport_size().width - px(2. * size.len(SIDE));
            let lines = window
                .text_system()
                .shape_text(
                    line.to_owned().into(),
                    px(size.caption),
                    &[run],
                    Some(width),
                    None,
                )
                .map_or(1, |lines| {
                    lines
                        .iter()
                        .map(|line| line.wrap_boundaries().len() + 1)
                        .sum()
                });
            1. + size.len(GAP) + lines as f32 * save_line_height(size)
        });
        let clearance = f32::from(row) * f32::from(rows) + save + f32::from(size.bar);
        // The path draws after this frame's bands are known, so it needs no second frame.
        path.update(cx, |path, _| path.clearance = clearance);
    }
}
