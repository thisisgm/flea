//! The shared tooltip plate and the default tooltip helper for controls.
use crate::{compositor, controls, list};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, Bounds, Context, Div, Edges, Element, ElementId,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Point, Position, Render,
    SharedString, Size, Stateful, Style, TextRun, Window,
};
use std::{cell::RefCell, rc::Rc};

#[cfg(test)]
use std::{cell::Cell, collections::HashMap};

#[cfg(test)]
#[derive(Default)]
struct LiveAnchors(HashMap<gpui::WindowId, Rc<Cell<usize>>>);

#[cfg(test)]
impl gpui::Global for LiveAnchors {}

/// Number of live owner-scoped tooltip anchors currently retained by `window` in `cx`.
#[cfg(test)]
pub(crate) fn live_anchor_count(window: gpui::WindowId, cx: &App) -> usize {
    cx.try_global::<LiveAnchors>()
        .and_then(|map| map.0.get(&window))
        .map_or(0, |count| count.get())
}

/// The space between a band and a tooltip hanging under or over it.
pub(crate) const TIP_GAP: f32 = 2.;

struct Anchor {
    bounds: Bounds<Pixels>,
    label: SharedString,
    #[cfg(test)]
    counter: Rc<Cell<usize>>,
}

impl Anchor {
    fn new(bounds: Bounds<Pixels>, label: SharedString, _window: &Window, _cx: &mut App) -> Self {
        #[cfg(test)]
        let counter = {
            if !_cx.has_global::<LiveAnchors>() {
                _cx.set_global(LiveAnchors::default());
            }
            let id = _window.window_handle().window_id();
            let count = Rc::clone(_cx.global_mut::<LiveAnchors>().0.entry(id).or_default());
            count.set(count.get() + 1);
            count
        };
        Self {
            bounds,
            label,
            #[cfg(test)]
            counter,
        }
    }
}

#[cfg(test)]
impl Drop for Anchor {
    fn drop(&mut self) {
        self.counter.set(self.counter.get() - 1);
    }
}

fn normalize_single_line(label: SharedString) -> SharedString {
    const BREAKS: [char; 5] = ['\r', '\n', '\u{0085}', '\u{2028}', '\u{2029}'];
    if !label.contains(BREAKS) {
        return label;
    }
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            chars.next_if_eq(&'\n');
            out.push(' ');
        } else if BREAKS.contains(&ch) {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    out.into()
}

/// A control's name on the surface plate with the muted hairline frame.
pub(crate) fn tip_plate(label: SharedString, window: &Window, cx: &App) -> Div {
    let label = normalize_single_line(label);
    let theme = cx
        .try_global::<crate::palette::Theme>()
        .copied()
        .unwrap_or_default();
    let face = list::Typeface::for_window(window, cx);
    let metrics = list::Metrics::for_typeface(&face);
    let run = TextRun {
        len: label.len(),
        font: face.font.clone(),
        color: theme.foreground,
        ..Default::default()
    };
    let natural = window
        .text_system()
        .layout_line(&label, face.caption, &[run], None)
        .width;
    // Leave a 2 px breathing margin inside the viewport when clamping an oversized label.
    let max_w = (window.viewport_size().width - px(2. * TIP_GAP)).max(px(0.));
    let chrome = px(2. * metrics.gap + 2.);
    let plate = div()
        .px(px(metrics.gap))
        .py(px(metrics.edge))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.muted_frame)
        .rounded(px(controls::control_radius(
            compositor::corner(cx),
            controls::Radius::Small,
        )))
        .text_color(theme.foreground)
        .text_size(face.caption)
        .font_family(face.font.family);
    if max_w > px(0.) && natural + chrome > max_w {
        plate.w(max_w).child(
            div()
                .min_w_0()
                .w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .line_clamp(1)
                .text_ellipsis()
                .child(label),
        )
    } else {
        plate.whitespace_nowrap().line_clamp(1).child(label)
    }
}

fn place_plate(
    bounds: Bounds<Pixels>,
    target: Bounds<Pixels>,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let size = bounds.size;
    let gap = px(TIP_GAP);
    let max_x = (viewport.width - size.width).max(px(0.));
    let x = if viewport.width > gap * 2. && size.width >= viewport.width - gap * 2. - px(0.5) {
        ((viewport.width - size.width) / 2.).max(px(0.))
    } else {
        bounds.origin.x.clamp(px(0.), max_x)
    };
    if target.is_empty() {
        let max_y = (viewport.height - size.height).max(px(0.));
        return point(x, bounds.origin.y.clamp(px(0.), max_y));
    }
    let below = target.bottom() + gap;
    let above = target.top() - gap - size.height;
    let y = if below + size.height <= viewport.height {
        below
    } else if above >= px(0.) {
        above
    } else if viewport.height - target.bottom() >= target.top() {
        below.min((viewport.height - size.height).max(px(0.)))
    } else {
        above.max(px(0.))
    };
    point(x, y)
}

struct TipPlacement {
    plate: AnyElement,
    anchor: Rc<RefCell<Anchor>>,
}

impl crate::leaf::Leaf for TipPlacement {
    type Prepaint = ();

    fn layout(&mut self, window: &mut Window, cx: &mut App) -> LayoutId {
        let plate = self.plate.request_layout(window, cx);
        window.request_layout(Style::default(), [plate], cx)
    }

    fn prepaint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let target = self.anchor.borrow().bounds;
        let origin = place_plate(bounds, target, window.viewport_size());
        self.plate.prepaint_at(origin, window, cx);
    }

    fn paint(&mut self, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
        self.plate.paint(window, cx);
    }
}

struct Tip {
    anchor: Rc<RefCell<Anchor>>,
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = self.anchor.borrow().label.clone();
        let named = words.clone();
        let plate = tip_plate(words, window, cx)
            .debug_selector(move || format!("flea-tip {named}"))
            .into_any_element();
        crate::leaf::Painted(TipPlacement {
            plate,
            anchor: self.anchor.clone(),
        })
    }
}

struct TipAnchorElement {
    label: SharedString,
    slot: Rc<RefCell<Option<Rc<RefCell<Anchor>>>>>,
}

impl Element for TipAnchorElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("flea-tip-anchor".into()))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(px(0.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let clipped = bounds.intersect(&window.content_mask().bounds);
        if clipped.is_empty() {
            return;
        }
        let Some(id) = id else {
            return;
        };
        let anchor = window.with_element_state::<Rc<RefCell<Anchor>>, _>(id, |state, window| {
            let anchor = state.unwrap_or_else(|| {
                Rc::new(RefCell::new(Anchor::new(
                    clipped,
                    self.label.clone(),
                    window,
                    cx,
                )))
            });
            {
                let mut data = anchor.borrow_mut();
                data.bounds = clipped;
                data.label = self.label.clone();
            }
            (anchor.clone(), anchor)
        });
        *self.slot.borrow_mut() = Some(anchor);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// Show `label` in Flea's standard tooltip outside the positioned `control` while the pointer rests on it.
pub(crate) fn tooltip(control: Stateful<Div>, label: impl Into<SharedString>) -> Stateful<Div> {
    let words = label.into();
    if words.is_empty() {
        return control;
    }
    let slot: Rc<RefCell<Option<Rc<RefCell<Anchor>>>>> = Rc::new(RefCell::new(None));
    let read = slot.clone();
    control
        .child(TipAnchorElement {
            label: words.clone(),
            slot,
        })
        .tooltip(move |window, cx| {
            let anchor = read.borrow().clone().unwrap_or_else(|| {
                Rc::new(RefCell::new(Anchor::new(
                    Bounds::default(),
                    words.clone(),
                    window,
                    cx,
                )))
            });
            cx.new(|_| Tip { anchor }).into()
        })
}
