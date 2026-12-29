//! The header's height while it is the window's own title bar, which every card and its scrim stay below.
use crate::{list::Metrics, state::Shell};
use flea::ui_logic_context_menus::fit::Rect;
use gpui::{
    anchored, div, point, prelude::*, px, App, Context, Div, Global, Pixels, Size, Window, WindowId,
};
use std::collections::HashMap;

/// Only windows whose header draws window buttons are listed; every other window keeps its cards edge to edge.
#[derive(Default)]
struct Bands(HashMap<WindowId, Pixels>);

impl Global for Bands {}

/// The height a card keeps clear at the top of this window, nothing unless the header draws window buttons.
pub(crate) fn band(window: &Window, cx: &App) -> Pixels {
    cx.try_global::<Bands>()
        .and_then(|bands| bands.0.get(&window.window_handle().window_id()).copied())
        .unwrap_or_default()
}

/// The window's size below that band.
pub(crate) fn room(window: &Window, cx: &App) -> Size<Pixels> {
    let mut size = window.viewport_size();
    size.height = (size.height - band(window, cx)).max(px(0.));
    size
}

/// The fit and pointer work area of a popup, expressed in window coordinates.
pub(crate) fn menu_work(window: &Window, cx: &App) -> Rect {
    let size = room(window, cx);
    Rect {
        x: 0.,
        y: band(window, cx).into(),
        w: size.width.into(),
        h: size.height.into(),
    }
}

/// Keep the painted menu at the window origin and let only the shield start below the title bar.
pub(crate) fn menu_layer(
    work: Rect,
    shield: impl Styled + IntoElement,
    menu: impl IntoElement,
) -> impl IntoElement {
    anchored().position(point(px(0.), px(0.))).child(
        div()
            .relative()
            .w(px(work.w))
            .h(px(work.y + work.h))
            .child(menu)
            .child(
                shield
                    .absolute()
                    .left(px(work.x))
                    .top(px(work.y))
                    .w(px(work.w))
                    .h(px(work.h)),
            ),
    )
}

impl Shell {
    /// The hidden sidebar's toggle, which the toolbar shows only then.
    pub(crate) fn rail_hidden(&self, cx: &App) -> bool {
        let rail = self.rail.as_ref();
        rail.is_some_and(|join| !join.host.read(cx).rail.shown())
    }

    /// Runs before the frame's layers are built, so a card and the header agree in the same frame.
    pub(crate) fn sync_title_band(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let sidebar = self.rail_hidden(cx);
        let buttons = self.window_buttons(sidebar, window, cx);
        let band = buttons.map_or(px(0.), |_| {
            px(Metrics::for_typeface(&self.active_typeface()).chrome)
        });
        if self.chrome.window_controls.band == band {
            return false;
        }
        self.chrome.window_controls.band = band;
        let id = window.window_handle().window_id();
        let bands = &mut cx.default_global::<Bands>().0;
        if band > px(0.) {
            bands.insert(id, band);
        } else {
            bands.remove(&id);
        }
        true
    }

    /// A card's layer: the whole window, or all of it below the header while that is the title bar.
    pub(crate) fn card_layer(&self) -> Div {
        div()
            .absolute()
            .top(self.chrome.window_controls.band)
            .left_0()
            .right_0()
            .bottom_0()
    }
}
