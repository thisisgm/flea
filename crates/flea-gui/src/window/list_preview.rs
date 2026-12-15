//! List and Grid preview settings, shared split geometry and drag state.
use super::{
    composition::{Geometry, Rect},
    startup::View,
};
use flea::jsondoc::Json;

pub(crate) const DEFAULT_SHARE: f32 = 0.33;
pub(crate) const DIVIDER_WIDTH: f32 = 1.0;
pub(crate) const LIST_MIN_WIDTH: f32 = 280.0;
pub(crate) const PREVIEW_MIN_WIDTH: f32 = 220.0;
pub(crate) const MIN_ROOM: f32 = LIST_MIN_WIDTH + DIVIDER_WIDTH + PREVIEW_MIN_WIDTH;

pub(super) fn stored_width(data: &Json) -> f32 {
    data.get("preview")
        .and_then(|preview| preview.get("listWidth"))
        .and_then(Json::as_f64)
        .unwrap_or(0.) as f32
}

fn enabled(data: &Json, key: &str) -> bool {
    data.get("preview")
        .and_then(|preview| preview.get(key))
        .and_then(Json::as_bool)
        == Some(true)
}

pub(crate) fn grid_enabled(data: &Json) -> bool {
    enabled(data, "grid")
}

pub(crate) fn is_split_view(view: View) -> bool {
    matches!(view, View::List | View::Grid)
}

pub(crate) fn pane_enabled(data: &Json, view: View) -> bool {
    toggle(data, view).is_some_and(|(_, enabled)| enabled)
}

pub(crate) fn toggle(data: &Json, view: View) -> Option<(&'static str, bool)> {
    match view {
        View::List => Some(("list", enabled(data, "list"))),
        View::Grid => Some(("grid", grid_enabled(data))),
        View::Columns => Some((
            "column",
            super::selection_preview::host::settings(data).column,
        )),
        View::Dual => None,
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
    pub(super) start_width: f32,
    pub live_width: Option<f32>,
}

impl Drag {
    pub fn begin(start: f32, width: f32) -> Self {
        Self {
            start,
            start_width: width,
            live_width: None,
        }
    }

    pub fn travel_to(&mut self, x: f32) {
        let travel = self.start - x;
        if self.live_width.is_some() || travel.abs() >= crate::dual::layout::CLICK_TRAVEL_PX {
            self.live_width = Some(self.start_width + travel);
        }
    }
}

pub(super) fn saved_percent(width: f32, room: f32) -> u32 {
    let scaled = 100. * width / room;
    let percent = if width <= PREVIEW_MIN_WIDTH {
        scaled.floor()
    } else if width >= (room - DIVIDER_WIDTH - LIST_MIN_WIDTH).floor() {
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
        if !is_split_view(view) || room < MIN_ROOM || !pane_enabled(data, view) {
            return;
        }
        let saved = stored_width(data);
        let width = drag.and_then(|drag| drag.live_width).unwrap_or_else(|| {
            room * if saved == 0. {
                DEFAULT_SHARE
            } else {
                saved / 100.
            }
        });
        let width = width
            .clamp(PREVIEW_MIN_WIDTH, room - DIVIDER_WIDTH - LIST_MIN_WIDTH)
            .floor();
        list.width = (room - width - DIVIDER_WIDTH).floor();
        let edge = list.x + list.width;
        self.list_preview_edge_x = Some(edge);
        self.list_preview = Some(Rect::at(edge + DIVIDER_WIDTH, list.y, width, list.height));
    }
}
