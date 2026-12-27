//! Settings > View "Window bar": how Trash wears every folder's look under its two choices beside "As shipped".
use super::pane::TrashPane;
use crate::window::composition_bar::WindowBar;
use crate::window::glass::producers::{backdrop, chrome_theme, Producer};
use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, Hsla, Window};

impl TrashPane {
    /// The inset beside the places, and whether the strip and rows wear every folder's look.
    pub fn set_bar(&mut self, inset: f32, bar: WindowBar, cx: &mut Context<Self>) {
        if (self.inset, self.bar) != (inset, bar) {
            (self.inset, self.bar) = (inset, bar);
            self.paint.borrow_mut().bar = bar;
            cx.notify();
        }
    }

    /// The listing's ground As shipped, else the window bar's own ground, as over every other folder.
    pub(super) fn strip_ground(
        &self,
        surface: Hsla,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        if self.bar.unified() {
            backdrop(Producer::Chrome, chrome_theme(window, cx).chrome())
        } else {
            backdrop(Producer::Listing, surface)
        }
    }

    /// The inset keeps the header and rows beside the places when the strip spans the window.
    pub(super) fn body(&self, header: AnyElement, list: impl IntoElement) -> Div {
        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .ml(px(self.inset))
            .flex()
            .flex_col()
            .child(header)
            .child(list)
    }
}
