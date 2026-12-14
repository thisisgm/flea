//! The native toolbar owns its painted controls and hosts the existing path surface.
use super::{
    mark::{divider, press_scale, resting_ink, Press, MARK},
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

const MODES: [(usize, View); 4] = [
    (5, View::List),
    (6, View::Columns),
    (7, View::Grid),
    (8, View::Dual),
];

pub(crate) fn action_label(catalog: &flea::i18n::I18n, action: &str) -> String {
    let key = match action {
        "back" => "historyBack",
        "up" => "parent",
        "copyAddress" => "copydirpath",
        other => other,
    };
    catalog.tr(&format!("keys.action.{key}"))
}

/// The copy mark after the path is the last control, so every earlier index keeps its place.
pub const COPY: usize = 10;
const PREVIEW: usize = 11;
/// The sidebar toggle sits at the leading edge of the toolbar, appended here so every earlier index keeps its place.
pub const SIDEBAR: usize = 12;
const CONTROL_COUNT: usize = 13;

pub const GLYPHS: [&str; CONTROL_COUNT] = [
    "arrow-left",
    "arrow-up",
    "search",
    "filter",
    "sort",
    "list",
    "columns",
    "grid",
    "dual",
    "sliders",
    "copy",
    "eye",
    "sidebar",
];
pub const ACTIONS: [&str; CONTROL_COUNT] = [
    "back",
    "up",
    "search",
    "filter",
    "sortNext",
    "viewList",
    "viewColumns",
    "viewGrid",
    "viewDual",
    "settings",
    "copyAddress",
    "togglePreview",
    "sidebar",
];
/// The order the keyboard walks the controls, as they stand left to right: the copy mark follows the path.
pub const ORDER: [usize; CONTROL_COUNT] = [SIDEBAR, 0, 1, COPY, 2, 3, 4, 5, 6, 7, 8, PREVIEW, 9];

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
    pub press: Option<Press>,
}

impl Control {
    pub fn set_pressed(&mut self, down: bool, now: Instant, reduced: bool) {
        if !down {
            self.pointer_down = false;
            self.press_origin = None;
            self.press_at = None;
        }
        if self.pressed != down {
            let from = press_scale(self.press, now, reduced).0;
            self.press = Some(Press {
                down,
                since: now,
                from,
            });
            self.pressed = down;
        }
    }
}

/// Theme.hitMin: a chrome button's hit box is at least this wide.
const HIT_MIN: f32 = 24.;
const MIN_ADDRESS_CAPTIONS: f32 = 6.;
// Grid uses Filter and Sort where List and Columns use Search and Preview.
const TOOLBAR_BUTTONS: f32 = 10.;
const TOOLBAR_DIVIDER_WIDTH: f32 = 2.;
const TOOLBAR_GAPS: f32 = 12.;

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

    /// Reserve readable address space even with the full Grid toolbar.
    pub(super) fn toolbar(face: &Typeface, width: Pixels) -> Self {
        let mut sizes = Self::at(face);
        let address = MIN_ADDRESS_CAPTIONS * f32::from(face.caption);
        let space =
            f32::from(width) - TOOLBAR_BUTTONS * sizes.slot - TOOLBAR_DIVIDER_WIDTH - address;
        let min = Metrics::for_typeface(face).edge;
        sizes.gap = ((space - 2. * sizes.pad) / TOOLBAR_GAPS)
            .floor()
            .clamp(min, sizes.gap);
        sizes.pad = ((space - TOOLBAR_GAPS * sizes.gap) / 2.)
            .floor()
            .clamp(min, sizes.pad);
        sizes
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
    /// The open Settings card, whose marks underneath are left undrawn.
    pub cover: crate::g2::settings_pages::cover::Cover,
    /// The pointer is over the path's own slot, which is what shows the copy mark.
    pub address_hovered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    pub view: View,
    pub preview: Option<bool>,
    /// The sidebar toggle only shows while Auto-hide is on: `Some(docked)`, else `None`.
    pub sidebar: Option<bool>,
    pub back: bool,
    pub up: bool,
    pub filter: bool,
    pub sort: bool,
    pub live: bool,
    pub corner: f32,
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
        for (index, focus) in self.focus.iter().enumerate() {
            self.frame.borrow_mut().controls[index].focused = focus.is_focused(window);
        }
        let sizes = Sizes::toolbar(
            &Typeface::for_window(window, cx),
            window.viewport_size().width,
        );
        let ink = |enabled| resting_ink(enabled, true, &palette);
        let mut right = div()
            .h_full()
            .flex()
            .items_center()
            .gap(px(sizes.gap))
            .flex_none();
        if self.inputs.view == View::Grid {
            right = right
                .child(self.button(
                    sizes,
                    3,
                    self.inputs.filter,
                    ink(self.inputs.filter),
                    palette.foreground,
                    cx,
                ))
                .child(self.button(
                    sizes,
                    4,
                    self.inputs.sort,
                    ink(self.inputs.sort),
                    palette.foreground,
                    cx,
                ));
        } else {
            right = right.child(self.button(
                sizes,
                2,
                true,
                palette.foreground,
                palette.foreground,
                cx,
            ));
        }
        let cover = self.frame.borrow().cover.clone();
        let hair = theme.rule(palette.foreground, crate::list::HAIRLINE);
        right = right.child(divider(hair, sizes.mark, cover.clone()));
        for (index, mode) in MODES {
            right = right.child(self.button(
                sizes,
                index,
                true,
                resting_ink(true, self.inputs.view == mode, &palette),
                palette.foreground,
                cx,
            ));
        }
        right = right
            .children(self.inputs.preview.map(|on| {
                self.button(
                    sizes,
                    PREVIEW,
                    true,
                    resting_ink(true, on, &palette),
                    palette.foreground,
                    cx,
                )
            }))
            .child(divider(hair, sizes.mark, cover.clone()))
            .child(self.button(sizes, 9, true, palette.foreground, palette.foreground, cx));
        let frame = self.frame.clone();
        let pointer_frame = self.frame.clone();
        let toolbar = div()
            .size_full()
            .relative()
            .child(crate::window::glass::producers::backdrop(
                crate::window::glass::producers::Producer::Chrome,
                chrome,
            ))
            .child(
                div()
                    .size_full()
                    .flex()
                    .gap(px(sizes.gap))
                    .px(px(sizes.pad))
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .gap(px(sizes.gap))
                            .flex_none()
                            .when_some(self.inputs.sidebar, |leading, docked| {
                                leading
                                    .child(self.button(
                                        sizes,
                                        SIDEBAR,
                                        true,
                                        resting_ink(true, docked, &palette),
                                        palette.foreground,
                                        cx,
                                    ))
                                    .child(divider(hair, sizes.mark, cover))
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
                    .child(right),
            );
        for control in &mut self.frame.borrow_mut().controls {
            control.hovered =
                control.pointer_over && control.visible && control.enabled && self.inputs.live;
            if !control.visible || !control.enabled || !self.inputs.live {
                control.pointer_down = false;
                control.set_pressed(false, cx.background_executor().now(), cx.reduce_motion());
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
