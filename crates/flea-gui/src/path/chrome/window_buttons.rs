//! The window's own buttons in the header: their reserved width, their two groups and the keyboard's walk.
use super::{
    ChromeView, Inputs, Sizes, CLOSE, FULLSCREEN, MAXIMIZE, MINIMIZE, MIN_ADDRESS_CAPTIONS, ORDER,
    SIDEBAR, TOOLBAR_BUTTONS, TOOLBAR_DIVIDER_WIDTH, TOOLBAR_END_PADS, TOOLBAR_GAPS,
};
use crate::{
    g2::settings_pages::cover::Cover,
    list::{Metrics, Typeface},
    path::mark::divider,
    window::window_controls::Layout,
};
use gpui::{div, prelude::*, px, Context, Div, Hsla, Pixels};

/// Both groups' width: the buttons, a gap around each and the hairline parting a group from the toolbar.
fn width(layout: &Layout, face: &Typeface) -> f32 {
    let (slot, metrics) = (Sizes::at(face).slot, Metrics::for_typeface(face));
    [layout.leading, layout.trailing]
        .into_iter()
        .map(|side| side.iter().flatten().count() as f32)
        .filter(|&count| count > 0.)
        .map(|count| count * (slot + metrics.edge) + metrics.edge + metrics.hairline)
        .sum()
}

/// A window too narrow for the toolbar beside every button keeps Close alone, then none, so nothing ever overlaps.
pub(crate) fn fit_window_buttons(
    layout: Layout,
    face: &Typeface,
    window: Pixels,
    sidebar: bool,
) -> Layout {
    let sidebar = f32::from(u8::from(sidebar));
    let toolbar = (TOOLBAR_BUTTONS + sidebar) * Sizes::at(face).slot
        + (TOOLBAR_DIVIDER_WIDTH + sidebar)
        + (TOOLBAR_GAPS + 2. * sidebar + TOOLBAR_END_PADS)
        + MIN_ADDRESS_CAPTIONS * f32::from(face.caption);
    let room = f32::from(window) - toolbar;
    [layout, layout.keep(|index| index == CLOSE)]
        .into_iter()
        .find(|layout| width(layout, face) <= room)
        .unwrap_or_else(|| layout.keep(|_| false))
}

impl Inputs {
    /// The header width the window's buttons take from the toolbar, none while they are hidden.
    pub(crate) fn window_reserve(&self, face: &Typeface) -> f32 {
        self.window
            .map_or(0., |buttons| width(&buttons.layout, face))
    }

    /// Whether a control that comes and goes is drawn now, so focus never rests on one that left.
    pub(crate) fn holds(&self, index: usize) -> bool {
        match index {
            SIDEBAR => self.sidebar.is_some(),
            MINIMIZE..=CLOSE => self
                .window
                .is_some_and(|buttons| buttons.layout.holds(index)),
            _ => true,
        }
    }

    /// The window state a button's mark and name follow: maximized for Maximize, fullscreen for Fullscreen.
    pub(super) fn window_toggled(&self, index: usize) -> bool {
        self.window.is_some_and(|buttons| match index {
            MAXIMIZE => buttons.maximized,
            FULLSCREEN => buttons.fullscreen,
            _ => false,
        })
    }
}

impl ChromeView {
    /// The arrow keys' order across the whole header; Tab still enters at the toolbar.
    pub(crate) fn walk(&self) -> Vec<usize> {
        let (leading, trailing) = self.inputs.window.map_or_else(Default::default, |buttons| {
            (buttons.layout.leading, buttons.layout.trailing)
        });
        leading
            .into_iter()
            .flatten()
            .chain(ORDER)
            .chain(trailing.into_iter().flatten())
            .collect()
    }

    /// Stands the window's buttons beside the toolbar; hidden, the toolbar comes back untouched.
    pub(super) fn beside_window_buttons(
        &self,
        toolbar: Div,
        sizes: Sizes,
        ink: Hsla,
        rule: Hsla,
        cover: &Cover,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(buttons) = self.inputs.window else {
            return toolbar;
        };
        let edge = Metrics::for_typeface(&self.path.read(cx).paint.borrow().typeface).edge;
        let mut group = |side: [Option<usize>; 4], leads: bool| {
            let marks: Vec<_> = side
                .into_iter()
                .flatten()
                .map(|index| self.button(sizes, index, true, ink, ink, cx))
                .collect();
            (!marks.is_empty()).then(|| {
                let line = || divider(rule, sizes.mark, cover.clone());
                div()
                    .h_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(edge))
                    .when(leads, |group| group.pl(px(edge)))
                    .when(!leads, |group| group.pr(px(edge)).child(line()))
                    .children(marks)
                    .when(leads, |group| group.child(line()))
            })
        };
        let leading = group(buttons.layout.leading, true);
        let trailing = group(buttons.layout.trailing, false);
        div()
            .size_full()
            .flex()
            .children(leading)
            .child(div().h_full().flex_1().min_w_0().child(toolbar))
            .children(trailing)
    }
}

#[cfg(test)]
#[path = "window_buttons_tests.rs"]
mod tests;
