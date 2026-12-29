//! The header's height while it is the window's own title bar, which every card and its scrim stay below.
use crate::{list::Metrics, state::Shell};
use gpui::{div, prelude::*, px, App, Context, Div, Global, Pixels, Size, Window, WindowId};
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

impl Shell {
    /// The hidden sidebar's toggle, which the toolbar shows only then.
    pub(crate) fn rail_hidden(&self, cx: &App) -> bool {
        let rail = self.rail.as_ref();
        rail.is_some_and(|join| !join.host.read(cx).rail.shown())
    }

    /// Runs before the frame's layers are built, so a card and the header agree in the same frame.
    pub(crate) fn sync_title_band(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sidebar = self.rail_hidden(cx);
        let buttons = self.window_buttons(sidebar, window, cx);
        let band = match buttons {
            Some(buttons) if buttons.layout.count() > 0 => {
                px(Metrics::for_typeface(&self.active_typeface()).chrome)
            }
            _ => px(0.),
        };
        if self.chrome.window_controls.band == band {
            return;
        }
        self.chrome.window_controls.band = band;
        let id = window.window_handle().window_id();
        let bands = &mut cx.default_global::<Bands>().0;
        if band > px(0.) {
            bands.insert(id, band);
        } else {
            bands.remove(&id);
        }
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
