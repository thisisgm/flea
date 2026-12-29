//! The window's own buttons in the header: their room, their two groups and the keyboard's walk.
use super::{
    ChromeView, Inputs, Sizes, CLOSE, FULLSCREEN, MAXIMIZE, MINIMIZE, MIN_ADDRESS_CAPTIONS, ORDER,
    SIDEBAR, TOOLBAR_BUTTONS, TOOLBAR_DIVIDER_WIDTH, TOOLBAR_END_PADS, TOOLBAR_GAPS,
};
use crate::{
    list::{Palette, Typeface},
    path::mark::{divider, resting_ink},
    window::window_controls::Layout,
};
use gpui::{div, prelude::*, px, Context, Div, Hsla, Pixels};

/// What the window buttons add to the toolbar's one row: a slot each, and a hairline for every side that has any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Extra {
    pub(super) buttons: f32,
    pub(super) sides: f32,
}

impl Extra {
    pub(super) fn of(layout: &Layout) -> Self {
        let held = |side: &[Option<usize>]| side.iter().flatten().count();
        let sides = [held(&layout.leading), held(&layout.trailing)];
        Self {
            buttons: sides.iter().sum::<usize>() as f32,
            sides: sides.iter().filter(|&&count| count > 0).count() as f32,
        }
    }

    /// The toolbar's own gap stands before every button and every hairline.
    pub(super) fn gaps(self) -> f32 {
        self.buttons + self.sides
    }
}

/// A window too narrow for the toolbar beside every button keeps Close alone, then none, so nothing ever overlaps.
pub(crate) fn fit_window_buttons(
    layout: Layout,
    face: &Typeface,
    window: Pixels,
    sidebar: bool,
) -> Layout {
    let (slot, sidebar) = (Sizes::at(face).slot, f32::from(u8::from(sidebar)));
    // Every gap and end pad keeps at least one pixel.
    let needs = |extra: Extra| {
        (TOOLBAR_BUTTONS + sidebar + extra.buttons) * slot
            + (TOOLBAR_DIVIDER_WIDTH + sidebar + extra.sides)
            + (TOOLBAR_GAPS + 2. * sidebar + extra.gaps() + TOOLBAR_END_PADS)
            + MIN_ADDRESS_CAPTIONS * f32::from(face.caption)
    };
    [layout, layout.keep(|index| index == CLOSE)]
        .into_iter()
        .find(|layout| needs(Extra::of(layout)) <= f32::from(window))
        .unwrap_or_else(|| layout.keep(|_| false))
}

impl Inputs {
    /// What the window's buttons add to the toolbar's row, nothing while they are hidden.
    pub(crate) fn window_extra(&self) -> Extra {
        self.window
            .map_or_else(Extra::default, |buttons| Extra::of(&buttons.layout))
    }

    pub(super) fn toolbar(&self, face: &Typeface, width: Pixels) -> Sizes {
        Sizes::toolbar(face, width, self.sidebar.is_some(), self.window_extra())
    }

    /// The window's own buttons work under a card too; the toolbar waits for the card to close.
    pub(super) fn usable(&self, index: usize) -> bool {
        index >= MINIMIZE || (self.live && !self.shaded)
    }

    /// The end padding the outermost window button takes into its hit box, leading then trailing, so the window's corner is part of it.
    pub(super) fn reach(&self, index: usize, pad: f32) -> [f32; 2] {
        self.window.map_or([0.; 2], |buttons| {
            let first = buttons.layout.leading.iter().flatten().next();
            let last = buttons.layout.trailing.iter().flatten().last();
            [first, last].map(|outer| if outer == Some(&index) { pad } else { 0. })
        })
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

    /// Stands the window's buttons beside the toolbar on its own gaps; hidden, the toolbar comes back untouched.
    pub(super) fn beside_window_buttons(
        &self,
        toolbar: Div,
        sizes: Sizes,
        palette: &Palette,
        rule: Hsla,
        chrome: Hsla,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(buttons) = self.inputs.window else {
            return toolbar;
        };
        let cover = self.frame.borrow().cover.clone();
        let mut group = |side: [Option<usize>; 4], leads: bool| {
            let marks: Vec<_> = side
                .into_iter()
                .flatten()
                .map(|index| {
                    // Fullscreen leaves nothing to maximize; the button keeps its place so none moves under the pointer.
                    let enabled = index != MAXIMIZE || !buttons.fullscreen;
                    let frame = self.frame.borrow();
                    let control = frame.controls[index];
                    let lit = frame.active || control.pointer_over || control.pressed;
                    drop(frame);
                    let resting = resting_ink(enabled, lit, palette);
                    self.button(sizes, index, enabled, resting, palette.foreground, cx)
                })
                .collect();
            (!marks.is_empty()).then(|| {
                let line = || {
                    divider(rule, sizes.mark, cover.clone())
                        .debug_selector(|| "chrome-window-divider".into())
                };
                div()
                    .h_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(sizes.gap))
                    .when(!leads, |group| group.pl(px(sizes.gap)).child(line()))
                    .children(marks)
                    .when(leads, |group| group.pr(px(sizes.gap)).child(line()))
            })
        };
        let leading = group(buttons.layout.leading, true);
        let trailing = group(buttons.layout.trailing, false);
        // The end padding belongs to the outermost button wherever a group stands.
        let toolbar = toolbar
            .when(leading.is_some(), |toolbar| toolbar.pl_0())
            .when(trailing.is_some(), |toolbar| toolbar.pr_0());
        let shade = self.inputs.shaded.then(|| {
            div()
                .debug_selector(|| "chrome-shade".into())
                .absolute()
                .inset_0()
                .occlude()
                .bg(chrome.opacity(flea::ui_logic_file_ops::card::scrim_alpha(0)))
        });
        div()
            .size_full()
            .flex()
            .children(leading)
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .relative()
                    .child(toolbar)
                    .children(shade),
            )
            .children(trailing)
    }
}

#[cfg(test)]
#[path = "window_buttons_tests.rs"]
mod tests;
