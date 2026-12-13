//! List preview settings, independent split geometry and drag state.
use super::{
    composition::{Geometry, Rect},
    startup::View,
};
use flea::jsondoc::Json;

const LIST_MIN_WIDTH: f32 = 280.;
const PREVIEW_MIN_WIDTH: f32 = 220.;
const LIST_PREVIEW_MIN_ROOM: f32 = LIST_MIN_WIDTH + 1. + PREVIEW_MIN_WIDTH;

pub(crate) fn enabled(data: &Json) -> bool {
    data.get("preview")
        .and_then(|preview| preview.get("list"))
        .and_then(Json::as_bool)
        == Some(true)
}

pub(crate) fn toggle(data: &Json, view: View) -> Option<(&'static str, bool)> {
    match view {
        View::List => Some(("list", enabled(data))),
        View::Columns => Some((
            "column",
            super::selection_preview::host::settings(data).column,
        )),
        View::Dual | View::Grid => None,
    }
}

#[derive(Default)]
pub(crate) struct Divider {
    pub drag: Option<Drag>,
    pub hovered: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct Drag {
    start: f32,
    width: f32,
    pub live_width: Option<f32>,
}

impl Drag {
    pub fn begin(start: f32, width: f32) -> Self {
        Self {
            start,
            width,
            live_width: None,
        }
    }

    pub fn travel_to(&mut self, x: f32) {
        let travel = self.start - x;
        if self.live_width.is_some() || travel.abs() >= crate::dual::layout::CLICK_TRAVEL_PX {
            self.live_width = Some(self.width + travel);
        }
    }
}

pub(super) fn saved_percent(width: f32, room: f32) -> u32 {
    let scaled = 100. * width / room;
    let percent = if width <= PREVIEW_MIN_WIDTH {
        scaled.floor()
    } else if width >= (room - 1. - LIST_MIN_WIDTH).floor() {
        scaled.ceil()
    } else {
        scaled.round()
    };
    percent.clamp(1., 100.) as u32
}

impl Geometry {
    pub(crate) fn split_list(&mut self, view: View, data: &Json, drag: Option<Drag>) {
        let list = &mut self.panes[0];
        let room = list.width;
        if view != View::List || room < LIST_PREVIEW_MIN_ROOM || !enabled(data) {
            return;
        }
        let saved = data
            .get("preview")
            .and_then(|preview| preview.get("listWidth"))
            .and_then(Json::as_f64)
            .unwrap_or(0.) as f32;
        let width = drag
            .and_then(|drag| drag.live_width)
            .unwrap_or_else(|| room * if saved == 0. { 0.33 } else { saved / 100. });
        let width = width
            .clamp(PREVIEW_MIN_WIDTH, room - 1. - LIST_MIN_WIDTH)
            .floor();
        list.width = (room - width - 1.).floor();
        let edge = list.x + list.width;
        self.list_preview_edge_x = Some(edge);
        self.list_preview = Some(Rect::at(edge + 1., list.y, width, list.height));
    }
}
