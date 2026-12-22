//! Measure the same controls the picker draws, using the active face and locale.
use super::answers::shaped_width;
use super::filename::WIDTH as FIELD;
use super::size::Size;
use super::view::{GAP, SIDE};
use super::Picker;
use crate::g2::status_feedback::caption;
use gpui::{px, Font, Window};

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
}
