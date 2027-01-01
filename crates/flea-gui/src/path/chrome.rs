//! The native toolbar owns its painted controls and hosts the existing path surface.
use super::{
    mark::{divider, resting_ink, MARK},
    view::PathView,
};
use crate::{
    list::{Metrics, Palette, Typeface},
    window::startup::View,
};
use gpui::{
    canvas, div, prelude::*, px, Bounds, Context, Entity, EventEmitter, FocusHandle, Pixels, Point,
    Window,
};
use std::{cell::RefCell, rc::Rc, time::Instant};

mod address;
mod button;
pub(crate) use crate::controls::{tip_plate, TIP_GAP};
mod controls;
mod window_buttons;

pub use controls::*;
pub(crate) use window_buttons::{fit_window_buttons, Extra};

#[derive(Clone, Copy, Debug, Default)]
pub struct Control {
    pub bounds: Option<Bounds<Pixels>>,
    #[cfg(test)]
    pub mark_bounds: Option<Bounds<Pixels>>,
    #[cfg(test)]
    pub mark_ink: Option<gpui::Hsla>,
    /// The sprite's drawn width in device pixels: its snapped bounds times its transform's scale.
    #[cfg(test)]
    pub mark_drawn: Option<f32>,
    pub visible: bool,
    /// Built this frame and so on the keyboard's walk; the copy mark stays reachable while it draws nothing.
    pub reachable: bool,
    pub enabled: bool,
    pub focused: bool,
    pub hovered: bool,
    pointer_over: bool,
    pub pressed: bool,
    /// The initiating left press owns the tap only until release or permanent cancellation.
    pub pointer_down: bool,
    pub press_origin: Option<Point<Pixels>>,
    pub press_at: Option<Instant>,
}

impl Control {
    pub(crate) fn contains(&self, at: Point<Pixels>) -> bool {
        self.bounds.is_some_and(|bounds| bounds.contains(&at))
    }

    pub fn set_pressed(&mut self, down: bool) {
        if !down {
            self.pointer_down = false;
            self.press_origin = None;
            self.press_at = None;
        }
        self.pressed = down;
    }
}

/// Theme.hitMin: a chrome button's hit box is at least this wide.
use crate::controls::HIT_MIN;
const MIN_ADDRESS_CAPTIONS: f32 = 6.;
/// Grid shows Search beside its Filter and Sort only while the path keeps room for this many captions.
const SEARCH_ADDRESS_CAPTIONS: f32 = 3. * MIN_ADDRESS_CAPTIONS;
// Grid has the most controls, including Filter, Sort, Preview and Copy.
const TOOLBAR_BUTTONS: f32 = 11.;
const TOOLBAR_DIVIDER_WIDTH: f32 = 3.;
const TOOLBAR_GAPS: f32 = 14.;
const TOOLBAR_END_PADS: f32 = 2.;

/// ChromeBar.qml and ChromeButton.qml at a text size: the band, the mark, its slot and focus ring, gaps and padding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub band: f32,
    pub mark: f32,
    pub slot: f32,
    pub ring: f32,
    pub gap: f32,
    pub pad: f32,
}

impl Sizes {
    pub fn at(face: &Typeface) -> Self {
        let metrics = Metrics::for_typeface(face);
        let mark = (MARK * f32::from(face.body) / 14.).round();
        let slot = HIT_MIN.max(mark);
        // Theme.chromeControlInset; the ring keeps the mark's parity so the mark sits centred in it.
        let inset = (f32::from(face.caption) / 4.)
            .round()
            .max(2. * metrics.hairline);
        let room = slot.min(metrics.chrome - metrics.hairline - 2. * inset);
        Self {
            band: metrics.chrome,
            mark,
            slot,
            ring: room - (room - mark).rem_euclid(2.),
            gap: metrics.gap,
            pad: metrics.pad,
        }
    }

    /// Reserve readable address space even with the full Grid toolbar, the sidebar toggle and the window's own buttons.
    pub(super) fn toolbar(face: &Typeface, width: Pixels, sidebar: bool, extra: Extra) -> Self {
        let mut sizes = Self::at(face);
        let address = MIN_ADDRESS_CAPTIONS * f32::from(face.caption);
        let sidebar = f32::from(u8::from(sidebar));
        let gaps = TOOLBAR_GAPS + 2. * sidebar + extra.gaps();
        let space = f32::from(width)
            - (TOOLBAR_BUTTONS + sidebar + extra.buttons) * sizes.slot
            - (TOOLBAR_DIVIDER_WIDTH + sidebar + extra.sides)
            - address;
        let floor = (space / (gaps + TOOLBAR_END_PADS)).floor().max(0.);
        let min = Metrics::for_typeface(face).edge.min(floor);
        sizes.gap = ((space - TOOLBAR_END_PADS * sizes.pad) / gaps)
            .floor()
            .clamp(min, sizes.gap);
        sizes.pad = ((space - gaps * sizes.gap) / TOOLBAR_END_PADS)
            .floor()
            .clamp(min, sizes.pad);
        sizes
    }

    /// Whether the Grid toolbar can add Search without shrinking a gap or cutting the path short.
    fn grid_search(face: &Typeface, width: Pixels, inputs: &Inputs) -> bool {
        let (sizes, extra) = (Self::at(face), inputs.window_extra());
        let sidebar = f32::from(u8::from(inputs.sidebar.is_some()));
        let absent_preview = f32::from(u8::from(inputs.preview.is_none()));
        let used = (TOOLBAR_BUTTONS + 1. + sidebar - absent_preview + extra.buttons) * sizes.slot
            + (TOOLBAR_GAPS + 1. + 2. * sidebar - 2. * absent_preview + extra.gaps()) * sizes.gap
            + TOOLBAR_DIVIDER_WIDTH
            + extra.sides
            + sidebar
            - absent_preview
            + TOOLBAR_END_PADS * sizes.pad;
        f32::from(width) >= used + SEARCH_ADDRESS_CAPTIONS * f32::from(face.caption)
    }

    /// Keep the mark's parity so centring never puts an odd-sized mark half a pixel high.
    pub fn inner(&self) -> f32 {
        self.band - (self.band - self.mark).rem_euclid(2.)
    }
}

#[test]
fn visual_geometry_toolbar_marks_keep_the_board_origin_at_14_and_20() {
    for (base, band, mark, top) in [(14, 30., 16., 7.), (20, 43., 23., 10.)] {
        let sizes = Sizes::at(&Typeface::omarchy_default().at_base(base));
        assert_eq!((sizes.band, sizes.mark), (band, mark));
        assert_eq!((sizes.inner() - sizes.mark) / 2., top);
    }
}

#[derive(Default)]
pub struct Frame {
    pub bounds: Option<Bounds<Pixels>>,
    pub controls: [Control; CONTROL_COUNT],
    active: bool,
    /// The open Settings card, whose marks underneath are left undrawn.
    pub cover: crate::g2::settings_pages::cover::Cover,
    /// The pointer is over the path's own slot, which is what shows the copy mark.
    pub address_hovered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub view: View,
    pub preview: Option<bool>,
    /// The sidebar toggle is unselected while the rail is hidden and absent while it is shown.
    pub sidebar: Option<bool>,
    pub back: bool,
    pub up: bool,
    pub filter: bool,
    pub sort: bool,
    /// A page stands over the folder, so the view modes, Preview and Copy have nothing to act on.
    pub covered: bool,
    pub live: bool,
    /// A card stands under the header, which is then only the title bar: its toolbar waits, the window buttons work.
    pub shaded: bool,
    pub corner: f32,
    /// The window's own buttons, absent wherever the desktop draws the titlebar.
    pub window: Option<crate::window::window_controls::Buttons>,
}

pub struct ChromeView {
    pub path: Entity<PathView>,
    pub inputs: Inputs,
    pub frame: Rc<RefCell<Frame>>,
    pub focus: [FocusHandle; CONTROL_COUNT],
    labels: button::Labels,
}

impl EventEmitter<&'static str> for ChromeView {}

impl ChromeView {
    pub fn new(path: Entity<PathView>, inputs: Inputs, cx: &mut Context<Self>) -> Self {
        let mut labels = button::Labels::default();
        labels.update(&path.read(cx).catalog);
        Self {
            path,
            inputs,
            frame: Default::default(),
            labels,
            focus: std::array::from_fn(|_| cx.focus_handle()),
        }
    }
}

impl Render for ChromeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        crate::window::motion_frame::built(crate::window::motion_frame::Slot::Chrome, cx);
        self.labels.update(&self.path.read(cx).catalog);
        let theme = crate::window::glass::producers::chrome_theme(window, cx);
        let mut palette = Palette::inherited(&window.text_style(), theme);
        let chrome = theme.chrome();
        palette.muted_frame = crate::palette::control_ink(chrome, palette.muted_frame);
        for control in &mut self.frame.borrow_mut().controls {
            if control.visible {
                control.bounds = None;
            }
            control.visible = false;
            control.reachable = false;
            control.enabled = false;
        }
        let face = Typeface::for_window(window, cx);
        let width = window.viewport_size().width;
        let grid = self.inputs.view == View::Grid;
        let show_search = !grid || Sizes::grid_search(&face, width, &self.inputs);
        if !show_search && self.focus[2].is_focused(window) {
            let next = if grid && self.inputs.filter {
                3
            } else if grid && self.inputs.sort {
                4
            } else if self.inputs.covered {
                8
            } else {
                5
            };
            window.focus(&self.focus[next], cx);
        }
        {
            let mut frame = self.frame.borrow_mut();
            frame.active = window.is_window_active();
            for (control, focus) in frame.controls.iter_mut().zip(&self.focus) {
                control.focused = focus.is_focused(window);
            }
        }
        let sizes = self.inputs.toolbar(&face, width);
        let ink = |enabled| resting_ink(enabled, true, &palette);
        let open = !self.inputs.covered;
        let mut right = div()
            .h_full()
            .flex()
            .items_center()
            .gap(px(sizes.gap))
            .flex_none();
        // Search leads in every view; Grid adds the Filter and Sort its missing header would hold.
        let lit = palette.foreground;
        if show_search {
            right = right.child(self.button(sizes, 2, true, lit, lit, cx));
        }
        if grid {
            for (index, on) in [(3, self.inputs.filter), (4, self.inputs.sort)] {
                right = right.child(self.button(sizes, index, on, ink(on), lit, cx));
            }
        }
        let cover = self.frame.borrow().cover.clone();
        let hair = theme.rule(palette.foreground, crate::list::HAIRLINE);
        right = right.child(divider(hair, sizes.mark, cover.clone()));
        for (index, mode) in MODES {
            right = right.child(self.button(
                sizes,
                index,
                open || mode == View::Dual,
                resting_ink(
                    open || mode == View::Dual,
                    self.inputs.view == mode,
                    &palette,
                ),
                palette.foreground,
                cx,
            ));
        }
        if let Some(on) = self.inputs.preview {
            let sep = divider(hair, sizes.mark, cover.clone());
            let sep = sep.debug_selector(|| "chrome-preview-divider".into());
            let btn = self.button(
                sizes,
                PREVIEW,
                open,
                resting_ink(open, on, &palette),
                palette.foreground,
                cx,
            );
            right = right.child(sep).child(btn);
        }
        right = right
            .child(divider(hair, sizes.mark, cover.clone()))
            .child(self.button(sizes, 9, true, palette.foreground, palette.foreground, cx));
        let frame = self.frame.clone();
        let pointer_frame = self.frame.clone();
        let row = div()
            .size_full()
            .flex()
            .gap(px(sizes.gap))
            .px(px(sizes.pad))
            .child(
                div()
                    .flex()
                    .gap(px(sizes.gap))
                    .flex_none()
                    .when_some(self.inputs.sidebar, |leading, shown| {
                        leading
                            .h_full()
                            .items_center()
                            .child(self.button(
                                sizes,
                                SIDEBAR,
                                true,
                                resting_ink(true, shown, &palette),
                                palette.foreground,
                                cx,
                            ))
                            .child(divider(hair, sizes.mark, cover.clone()))
                    })
                    .child(self.button(
                        sizes,
                        0,
                        self.inputs.back,
                        ink(self.inputs.back),
                        palette.foreground,
                        cx,
                    ))
                    .child(self.button(
                        sizes,
                        1,
                        self.inputs.up,
                        ink(self.inputs.up),
                        palette.foreground,
                        cx,
                    )),
            )
            .child(self.address(sizes, &palette, cx))
            .child(right);
        let row = self.beside_window_buttons(row, sizes, &palette, hair, chrome, cx);
        let toolbar = div()
            .size_full()
            .relative()
            .child(crate::window::glass::producers::backdrop(
                crate::window::glass::producers::Producer::Chrome,
                chrome,
            ))
            .child(row);
        for (index, control) in self.frame.borrow_mut().controls.iter_mut().enumerate() {
            let usable = control.visible && control.enabled && self.inputs.usable(index);
            control.hovered = control.pointer_over && usable;
            if !usable {
                control.pointer_down = false;
                control.set_pressed(false);
            }
        }
        toolbar
            .child(div().absolute().bottom_0().w_full().h(px(1.)).bg(hair))
            .child(
                canvas(
                    move |bounds, _, _| frame.borrow_mut().bounds = Some(bounds),
                    move |_, _, window, _| super::tap::observe(pointer_frame.clone(), window),
                )
                .absolute()
                .size_full(),
            )
    }
}

pub struct PanePath {
    pub path: Entity<PathView>,
    pub side: usize,
}

impl Render for PanePath {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let probe = self.path.read_with(cx, |view, _| view.probe.clone());
        super::probe::wrap(
            div()
                .size_full()
                .child(super::render::pane_strip(&self.path, self.side, cx)),
            self.path.clone(),
            1 + self.side,
            probe,
        )
    }
}
