//! The marks a card draws: a row's own mark, the alert, and a job's Spinner.qml spiral crawl, painted from static data.
use crate::feedback::spinner;
use gpui::{
    px, size, App, Bounds, Element, ElementId, EntityId, GlobalElementId, Hsla, InspectorElementId,
    LayoutId, Pixels, ShapedLine, SharedString, Style, TextRun, TransformationMatrix, Window,
};
use std::{cell::Cell, rc::Rc};

/// The alert triangle a failed job carries, Lucide's cut at the board's path data.
pub const ALERT: (&str, &[u8]) = (
    "flea-op1:alert",
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M12 3 21.75 21H2.25z M12 10v4 M12 18h.01"/></svg>"#,
);

/// What one mark paints.
#[derive(Clone)]
pub enum Paint {
    Svg(SharedString, &'static [u8]),
    // One persistent spiral per job, at a fixed time or crawling; the mode names it for accessibility.
    Spiral {
        id: u64,
        mode: spinner::Mode,
        still: Option<f32>,
        frame: Rc<SpiralFrame>,
    },
}

#[derive(Default)]
pub struct SpiralFrame {
    target: Option<EntityId>,
    requested: Cell<bool>,
}

impl SpiralFrame {
    pub(super) fn for_target(target: EntityId) -> Self {
        Self {
            target: Some(target),
            ..Self::default()
        }
    }
}

pub struct Glyph {
    pub paint: Paint,
    pub side: f32,
    pub ink: Hsla,
}

impl Glyph {
    pub fn svg((key, data): (&'static str, &'static [u8]), side: f32, ink: Hsla) -> Self {
        Self {
            paint: {
                let (key, data) = crate::glyph_cut::styled(key, data);
                Paint::Svg(key, data)
            },
            side,
            ink,
        }
    }
}

impl Element for Glyph {
    type RequestLayoutState = ();
    type PrepaintState = Option<Rc<spinner::Crawl>>;

    fn id(&self) -> Option<ElementId> {
        match self.paint {
            Paint::Spiral { id, .. } => Some(("omi-job", id).into()),
            _ => None,
        }
    }
    fn a11y_role(&self) -> Option<gpui::Role> {
        matches!(self.paint, Paint::Spiral { .. }).then_some(gpui::Role::Image)
    }
    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        if let Paint::Spiral { mode, .. } = self.paint {
            node.set_label(mode.label());
        }
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(px(self.side).into(), px(self.side).into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let Paint::Spiral {
            mode, still, frame, ..
        } = &self.paint
        else {
            return None;
        };
        window.with_element_state(
            id.expect("Omi job id"),
            |state: Option<Rc<spinner::Crawl>>, window| {
                let mark = state.unwrap_or_default();
                mark.set(*mode);
                mark.show_spiral(true, self.ink);
                mark.place(bounds, window);
                mark.prepare_with(!cx.reduce_motion(), *still, window, cx, |window, cx| {
                    if !frame.requested.replace(true) {
                        let target = frame.target.unwrap_or_else(|| window.current_view());
                        spinner::request_frame_for(target, window, cx);
                    }
                });
                (Some(Rc::clone(&mark)), mark)
            },
        )
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        match &self.paint {
            Paint::Svg(key, data) => {
                let _ = window.paint_svg(
                    crate::controls::snapped(bounds, window),
                    key.clone(),
                    Some(data),
                    TransformationMatrix::unit(),
                    self.ink,
                    cx,
                );
            }
            Paint::Spiral { .. } => {
                if let Some(mark) = prepared {
                    mark.paint(window);
                }
            }
        }
    }
}

/// One line of text with letter spacing, which GPUI's text style lacks: shaped once per layout, each glyph moved along by the tracking.
pub struct Tracked {
    pub text: SharedString,
    pub size: f32,
    pub line: f32,
    pub track: f32,
    pub ink: Hsla,
}

impl Element for Tracked {
    type RequestLayoutState = ShapedLine;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ShapedLine) {
        let font = window.text_style().font();
        let run = TextRun {
            len: self.text.len(),
            font,
            color: self.ink,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped =
            window
                .text_system()
                .shape_line(self.text.clone(), px(self.size), &[run], None);
        let width = crate::g2::status_feedback::caption::width(&shaped, px(self.track));
        let style = Style {
            size: size(width.into(), px(self.line).into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), shaped)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut ShapedLine,
        _: &mut Window,
        _: &mut App,
    ) {
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut ShapedLine,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        crate::g2::status_feedback::caption::Tracked {
            text: self.text.clone(),
            font: window.text_style().font(),
            size: px(self.size),
            line: px(self.line),
            tracking: px(self.track),
            color: self.ink,
        }
        .paint(None, None, bounds, shaped, &mut (), window, cx);
    }
}
