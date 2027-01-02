//! The cold form as one Element; text is shaped in prepaint and reused by paint.
use super::{dialog::Focus, view::NetworkView};
use crate::g2::file_ops::palette::CardPalette;
use gpui::{
    point, px, quad, relative, size, App, BorderStyle, Bounds, Element, ElementId, Entity,
    GlobalElementId, GlyphRun, Hsla, InspectorElementId, LayoutId, Pixels, Point, Style, TextRun,
    Window,
};

pub const WIDTH: f32 = 499.;
pub const HEIGHT: f32 = 610.;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub(super) fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(point(px(self.x), px(self.y)), size(px(self.w), px(self.h)))
    }
}
pub(super) fn field_y(focus: Focus) -> Option<f32> {
    match focus {
        Focus::Label => Some(126.),
        Focus::Host | Focus::Port => Some(191.),
        Focus::Path => Some(256.),
        Focus::Domain => Some(321.),
        Focus::User => Some(386.),
        Focus::Password => Some(451.),
        _ => None,
    }
}

pub struct Text {
    pub field: Option<Focus>,
    pub rect: Rect,
    /// Test observation only: the string this run was shaped from.
    #[cfg(test)]
    pub source: gpui::SharedString,
    pub run: GlyphRun,
    pub ink: Hsla,
    pub clip: Option<Rect>,
}
pub struct BoxPaint {
    /// The field a caret, selection or preedit mark belongs to, so it moves with that field's text.
    pub field: Option<Focus>,
    pub rect: Rect,
    pub fill: Hsla,
    pub border: Hsla,
    pub radius: f32,
    pub border_width: f32,
    pub square_leading: bool,
    pub edge: Option<Hsla>,
    pub clip: Option<Rect>,
}
#[derive(Default)]
pub struct Drawn {
    pub ime: crate::path::field::Line,
    pub tracking: f32,
    pub(super) scale: f32,
    pub revision: u64,
    pub text: Vec<Text>,
    pub boxes: Vec<BoxPaint>,
    pub hits: Vec<(Focus, Rect)>,
    pub(super) fields: Vec<(Focus, Rect)>,
    pub origin: (f32, f32),
    pub(super) offset: (f32, f32),
    pub(super) built_size: (f32, f32),
    pub card: Option<Rect>,
    pub body_height: f32,
    pub(super) bar: crate::g2::quick_look_overlay::scroller::Scroll,
    pub(super) status_y: Option<f32>,
    /// The part of the body that paints its rows.
    pub(super) shown: Option<Rect>,
}

impl Drawn {
    pub(super) fn label(
        &mut self,
        text: &str,
        rect: Rect,
        ink: Hsla,
        font_size: f32,
        bold: bool,
        window: &Window,
    ) {
        let weight = if bold {
            gpui::FontWeight::BOLD
        } else {
            window.text_style().font().weight
        };
        self.label_weight(text, rect, ink, (font_size, weight), window);
    }

    pub(super) fn label_weight(
        &mut self,
        text: &str,
        rect: Rect,
        ink: Hsla,
        (font_size, weight): (f32, gpui::FontWeight),
        window: &Window,
    ) {
        let mut font = window.text_style().font();
        font.weight = weight;
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .layout_line(text, px(font_size * self.scale), &[run], None);
        let line = if rect.h == 14. * self.scale && self.tracking != 0. {
            let mut runs = line.runs.clone();
            for run in &mut runs {
                run.glyphs = run
                    .glyphs
                    .iter()
                    .cloned()
                    .map(|mut glyph| {
                        glyph.position.x +=
                            px(text[..glyph.index].chars().count() as f32 * self.tracking);
                        glyph
                    })
                    .collect();
            }
            std::sync::Arc::new(gpui::LineLayout {
                font_size: line.font_size,
                width: line.width
                    + px(text.chars().count().saturating_sub(1) as f32 * self.tracking),
                ascent: line.ascent,
                descent: line.descent,
                runs,
                len: line.len,
            })
        } else {
            line
        };
        self.text.push(Text {
            field: None,
            rect,
            #[cfg(test)]
            source: gpui::SharedString::from(text.to_owned()),
            run: GlyphRun::new(line),
            ink,
            clip: None,
        });
    }
    /// Draws the bytes `piece` of the last label in `ink`, cut from the same shaped line, so the line keeps its shape.
    pub(super) fn ink_piece(&mut self, piece: std::ops::Range<usize>, ink: Hsla) {
        let Some(last) = self.text.last_mut() else {
            return;
        };
        let line = last.run.line().clone();
        let part = |inside: bool| {
            std::sync::Arc::new(gpui::LineLayout {
                font_size: line.font_size,
                width: line.width,
                ascent: line.ascent,
                descent: line.descent,
                runs: line
                    .runs
                    .iter()
                    .map(|run| gpui::ShapedRun {
                        font_id: run.font_id,
                        glyphs: run
                            .glyphs
                            .iter()
                            .filter(|glyph| piece.contains(&glyph.index) == inside)
                            .cloned()
                            .collect(),
                    })
                    .collect(),
                len: line.len,
            })
        };
        last.run = GlyphRun::new(part(false));
        let text = Text {
            field: last.field,
            rect: last.rect,
            #[cfg(test)]
            source: last
                .source
                .get(piece.clone())
                .unwrap_or_default()
                .to_owned()
                .into(),
            run: GlyphRun::new(part(true)),
            ink,
            clip: last.clip,
        };
        self.text.push(text);
    }
    pub(super) fn control(&mut self, focus: Focus, rect: Rect, view: &NetworkView, active: bool) {
        let p = view.palette;
        let focused = active && !view.model.busy() && view.model.focus == focus;
        let (fill, border, border_width) = crate::controls::field_paint(p.controls, focused, false);
        self.boxes.push(BoxPaint {
            field: None,
            rect,
            fill,
            border,
            radius: crate::controls::control_radius(p.radius, crate::controls::Radius::Standard),
            border_width,
            square_leading: false,
            edge: None,
            clip: None,
        });
        self.fields.push((focus, rect));
        let mut hit = rect.with_hit_height();
        if focus == Focus::Password {
            hit.w -= super::marks::eye_rect(rect, view.scale).w;
        }
        self.hits.push((focus, hit));
    }
}

/// A field's text, selection and caret move as one left-to-right unit in a mirrored window.
fn field_unit(
    drawn: &Drawn,
    field: Option<Focus>,
    origin: Point<Pixels>,
    window: &mut Window,
    paint: impl FnOnce(&mut Window),
) {
    match field.and_then(|focus| drawn.fields.iter().find(|(field, _)| *field == focus)) {
        Some((_, rect)) => window.with_unmirrored(rect.bounds() + origin, paint),
        None => paint(window),
    }
}

pub struct NetworkElement(pub Entity<NetworkView>);
impl Element for NetworkElement {
    type RequestLayoutState = ();
    type PrepaintState = CardPalette;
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
    ) -> (LayoutId, ()) {
        (
            window.request_layout(
                Style {
                    size: size(relative(1.).into(), relative(1.).into()),
                    ..Style::default()
                },
                None,
                cx,
            ),
            (),
        )
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> CardPalette {
        let view = self.0.read(cx);
        let mut drawn = view.drawn.borrow_mut();
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if view.model.opened
            && (drawn.revision != view.revision || drawn.card.is_none() || drawn.built_size != size)
        {
            let bar = drawn.bar;
            *drawn = Drawn::build(view, size.0, size.1, window);
            drawn.built_size = size;
            drawn.layout_bar(view, bar);
        }
        let offset = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
        drawn.origin.0 += offset.0 - drawn.offset.0;
        drawn.origin.1 += offset.1 - drawn.offset.1;
        drawn.offset = offset;
        view.palette
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        p: &mut CardPalette,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.0.read(cx);
        let drawn = view.drawn.borrow();
        // Prepaint already included the moving element's offset in the hit-test origin.
        let origin = point(px(drawn.origin.0), px(drawn.origin.1));
        for b in &drawn.boxes {
            let mut rect = b.rect.bounds();
            rect.origin += origin;
            let trailing = px(b.radius);
            let leading = if b.square_leading { px(0.) } else { trailing };
            let radii = gpui::Corners {
                top_left: leading,
                bottom_left: leading,
                top_right: trailing,
                bottom_right: trailing,
            };
            let paint = quad(
                rect,
                radii,
                b.fill,
                px(b.border_width),
                b.border,
                BorderStyle::Solid,
            );
            let clip = b.clip.map(|clip| {
                let mut bounds = clip.bounds();
                bounds.origin += origin;
                gpui::ContentMask { bounds }
            });
            field_unit(&drawn, b.field, origin, window, |window| {
                window.with_content_mask(clip, |window| {
                    window.paint_quad(paint);
                    if let Some(edge) = b.edge {
                        crate::controls::paint_edge(rect, edge, window);
                    }
                })
            });
        }
        for text in &drawn.text {
            let line = text.run.line();
            let at = origin
                + point(
                    px(text.rect.x),
                    px(text.rect.y)
                        + (px(text.rect.h) - line.ascent - line.descent) / 2.
                        + line.ascent,
                );
            let clip = text.clip.unwrap_or(text.rect);
            let mask = Bounds::new(
                origin + point(px(clip.x), px(clip.y)),
                size(px(clip.w), px(clip.h)),
            );
            field_unit(&drawn, text.field, origin, window, |window| {
                window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
                    let _ = window.paint_glyph_run(at, &text.run, text.ink);
                })
            });
        }
        super::marks::paint(view, &drawn, origin, p, window, cx);
        let mut registered = None;
        if view.model.opened
            && !view.model.busy()
            && !view.model.committed
            && view.focus.is_focused(window)
            && (view.input.editing || view.model.focus == Focus::Password)
            && let Some((_, rect)) = drawn.fields.iter().find(|(focus, rect)| {
                *focus == view.model.focus
                    && drawn
                        .body()
                        .is_some_and(|body| rect.y < body.y + body.h && rect.y + rect.h > body.y)
            })
        {
            let bounds = Bounds::new(
                origin + point(px(rect.x), px(rect.y)),
                size(px(rect.w), px(rect.h)),
            );
            registered = view.input.session();
            window.handle_input(
                &view.focus,
                gpui::ElementInputHandler::new(bounds, self.0.clone()),
                cx,
            );
        }
        drop(drawn);
        view.drawn.borrow_mut().ime.registered = registered;
    }
}

mod ime;
