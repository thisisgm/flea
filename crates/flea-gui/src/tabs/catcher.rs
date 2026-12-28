//! A native Bottom-layer destination identifies desktop tab drops without guessing from cancellation.
use super::transfer;
use crate::state::Shell;
#[cfg(unix)]
use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
use gpui::{
    div,
    prelude::*,
    px, size, AnyWindowHandle, App, AppContext, Bounds, Context, DisplayId, Pixels, Point, Render,
    Task, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind,
    WindowOptions,
};
use std::{cell::RefCell, rc::Rc};

// Each catcher with its display's compositor origin, which turns a catcher-local point into a global one.
type Mapped = Vec<(AnyWindowHandle, Point<Pixels>)>;
type Opening = Task<gpui::Result<WindowHandle<Catcher>>>;

#[derive(Clone, Default)]
pub(crate) struct Catchers {
    windows: Rc<RefCell<Mapped>>,
    payload: Rc<RefCell<Option<String>>>,
    // Dropping a request that has not run yet cancels it, so a close never leaves a late catcher behind.
    pending: Rc<RefCell<Vec<Opening>>>,
}

impl Catchers {
    /// The live Bottom-layer catchers, one per display while a tab drag is out.
    pub fn count(&self) -> usize {
        self.windows.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn pending_count(&self) -> usize {
        self.pending.borrow().len()
    }

    pub fn contains(&self, window: AnyWindowHandle) -> bool {
        self.windows
            .borrow()
            .iter()
            .any(|(handle, _)| *handle == window)
    }

    /// The drop's global point: the catcher's display origin plus the position inside the catcher.
    pub fn global(&self, window: AnyWindowHandle, at: Point<Pixels>) -> Option<Point<Pixels>> {
        let windows = self.windows.borrow();
        let (_, origin) = windows.iter().find(|(handle, _)| *handle == window)?;
        Some(*origin + at)
    }

    // The shared drag router names windows by id.
    pub fn handle(&self, window: u64) -> Option<AnyWindowHandle> {
        self.windows
            .borrow()
            .iter()
            .map(|(handle, _)| *handle)
            .find(|handle| handle.window_id().as_u64() == window)
    }

    pub fn accepts(&self, window: AnyWindowHandle, payload: &str) -> bool {
        self.contains(window) && self.payload.borrow().as_deref() == Some(payload)
    }

    pub fn open(&self, payload: &str, cx: &mut App) {
        self.close(cx);
        #[cfg(not(unix))]
        {
            let _ = payload;
            return;
        }
        #[cfg(unix)]
        {
            let mut pending = Vec::new();
            for display in cx.displays() {
                let windows = self.windows.clone();
                let origin = display.bounds().origin;
                // The catcher registers while its window is built, so no later turn can miss it.
                pending.push(cx.open_window(options(display.id()), move |window, cx| {
                    windows.borrow_mut().push((window.window_handle(), origin));
                    cx.new(|_| Catcher)
                }));
            }
            if !pending.is_empty() {
                *self.payload.borrow_mut() = Some(payload.into());
            }
            *self.pending.borrow_mut() = pending;
        }
    }

    pub fn close(&self, cx: &mut App) {
        *self.payload.borrow_mut() = None;
        self.pending.borrow_mut().clear();
        let windows = std::mem::take(&mut *self.windows.borrow_mut());
        for (window, _) in windows {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
}

#[cfg(unix)]
pub(crate) fn options(display: DisplayId) -> WindowOptions {
    WindowOptions {
        app_id: Some(crate::window::APP_ID.into()),
        display_id: Some(display),
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Point::default(),
            size(px(0.), px(0.)),
        ))),
        focus: false,
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "flea-tab-tearoff".into(),
            layer: Layer::Bottom,
            anchor: Anchor::all(),
            exclusive_zone: Some(px(-1.)),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        sustain_high_rate_presents: false,
        ..Default::default()
    }
}

struct Catcher;
impl Render for Catcher {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

impl Shell {
    /// A catcher drop asks the committed policy where it landed against the source window; only a tear-off outcome spawns.
    pub(crate) fn take_desktop_tab(
        &mut self,
        payload: &str,
        at: Point<Pixels>,
    ) -> Option<transfer::TearOff> {
        if payload != self.strip.bar.out_payload {
            return None;
        }
        let (rect, strip) = (self.strip.geometry.rect, self.strip.geometry.strip);
        let now = self.tab_now();
        self.with_tabs(|bar, panes| {
            bar.catcher_drop(panes, rect, strip, f64::from(at.x), f64::from(at.y), now)
        })
    }
}
