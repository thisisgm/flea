//! A bounded image composition Element; all geometry and shaping happen before paint.
use super::{host::OutputView, model::Card};
use flea::ui_logic_print_convert::{composition::Background, geometry::Composition};
use gpui::{
    fill, point, px, relative, size, App, Bounds, ContentMask, Corners, Element, ElementId, Font,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, Point, RenderImage, ShapedLine,
    SharedString, Style, TextRun, Window,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

#[derive(Default)]
pub struct Labels {
    key: Option<(Font, f32, Hsla, f32)>,
    texts: Vec<SharedString>,
    lines: Vec<ShapedLine>,
}

#[derive(Default)]
pub(super) struct PreviewGeometry {
    pub items: Vec<(usize, Bounds<Pixels>)>,
    pub marked: Option<usize>,
    pub thumbnails: bool,
    #[cfg(test)]
    pub bounds: Bounds<Pixels>,
}

impl PreviewGeometry {
    pub fn can_reorder(&self, from: usize, to: usize) -> bool {
        self.marked == Some(from) && self.items.iter().any(|(index, _)| *index == to)
    }

    pub fn hit(&self, point: Point<Pixels>) -> Option<usize> {
        self.items
            .iter()
            .find_map(|(index, bounds)| bounds.contains(&point).then_some(*index))
    }
}

pub(super) struct PreviewFrame {
    origin: Point<Pixels>,
    composition: Option<Composition>,
    items: Vec<(usize, Bounds<Pixels>)>,
    clip: Bounds<Pixels>,
}

pub(super) struct Preview {
    scale: crate::g2::type_scale::TypeScale,
    painted: Rc<RefCell<PreviewGeometry>>,
    composition: Option<Composition>,
    images: Vec<Arc<RenderImage>>,
    digits: Vec<SharedString>,
    filenames: Vec<SharedString>,
    labels: Rc<RefCell<Labels>>,
    focused: Option<usize>,
    paint_focus: bool,
    background: Background,
    palette: crate::g2::file_ops::palette::CardPalette,
}

impl Preview {
    pub fn new(view: &OutputView) -> Self {
        let mut out = Self {
            scale: view.scale,
            painted: view.preview.clone(),
            composition: None,
            images: vec![],
            digits: vec![],
            filenames: vec![],
            labels: view.labels.clone(),
            focused: None,
            paint_focus: false,
            background: Background::Transparent,
            palette: view.palette,
        };
        let (Some(Card::Combine(c)), Some(selection)) = (&view.model.card, &view.model.selection)
        else {
            return out;
        };
        if let Some(ordered) = selection
            .files
            .iter()
            .map(|f| view.thumbnails.iter().find(|t| t.path == f.path))
            .collect::<Option<Vec<_>>>()
        {
            let sizes = ordered.iter().map(|t| t.size).collect::<Vec<_>>();
            out.composition = Composition::new(&sizes, &c.settings).ok();
            out.images = ordered.iter().map(|t| t.image.clone()).collect();
        }
        let locale = view.catalog.locale();
        if out.composition.is_some() {
            out.digits = (1..=selection.files.len())
                .map(|n| locale.format_count(n as i64).into())
                .collect();
        }
        out.filenames = selection
            .files
            .iter()
            .enumerate()
            .map(|(i, file)| {
                let name = file.path.rsplit('/').next().unwrap_or("");
                format!(
                    "{}. {}",
                    locale.format_count((i + 1) as i64),
                    flea::bytename::display(name)
                )
                .into()
            })
            .collect();
        out.focused = c.focused;
        out.paint_focus = view.paints_focus(super::model::Focus::Preview);
        out.background = c.settings.background;
        out
    }
}

impl Element for Preview {
    type RequestLayoutState = ();
    type PrepaintState = PreviewFrame;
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
                    ..Default::default()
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
        _: &mut App,
    ) -> PreviewFrame {
        let clip = bounds.intersect(&window.content_mask().bounds);
        let origin = bounds.origin;
        let mut composition = self.composition.as_ref().map(|composition| {
            composition.fitted(
                f64::from(f32::from(bounds.size.width)),
                f64::from(f32::from(bounds.size.height)),
                f64::from(f32::from(self.scale.px(14.))),
            )
        });
        let badge_room = f64::from(f32::from(self.scale.px(24.)));
        if composition.as_ref().is_some_and(|c| {
            c.tiles
                .iter()
                .any(|tile| tile.width < badge_room || tile.height < badge_room)
        }) {
            composition = None;
        }
        let pitch = self.scale.px(22.);
        let (items, texts) = if let Some(c) = &composition {
            (
                c.tiles
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        (
                            i,
                            Bounds::new(
                                origin + point(px(r.x as f32), px(r.y as f32)),
                                size(px(r.width as f32), px(r.height as f32)),
                            ),
                        )
                    })
                    .collect::<Vec<_>>(),
                self.digits.clone(),
            )
        } else {
            let inset = self.scale.px(8.);
            let room = ((bounds.size.height - inset * 2.) / pitch).floor().max(0.) as usize;
            let start = self
                .focused
                .unwrap_or(0)
                .saturating_add(2)
                .saturating_sub(room)
                .min(self.filenames.len().saturating_sub(room));
            let texts = self
                .filenames
                .iter()
                .skip(start)
                .take(room)
                .cloned()
                .collect::<Vec<_>>();
            let items = (0..texts.len())
                .map(|row| {
                    (
                        start + row,
                        Bounds::new(
                            origin + point(inset, inset + pitch * row as f32),
                            size((bounds.size.width - inset * 2.).max(px(0.)), pitch),
                        ),
                    )
                })
                .collect();
            (items, texts)
        };
        let mut cache = self.labels.borrow_mut();
        let key = (
            window.text_style().font(),
            window.scale_factor(),
            self.palette.controls.fg,
            self.scale.caption,
        );
        if cache.key.as_ref() != Some(&key) || cache.texts != texts {
            cache.lines = texts
                .iter()
                .map(|text| {
                    window.text_system().shape_line(
                        text.clone(),
                        px(self.scale.caption),
                        &[TextRun {
                            len: text.len(),
                            font: key.0.clone(),
                            color: self.palette.controls.fg,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        None,
                    )
                })
                .collect();
            cache.texts = texts;
            cache.key = Some(key);
        }
        PreviewFrame {
            origin,
            composition,
            items,
            clip,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut PreviewFrame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let labels = self.labels.borrow();
        let mut painted = self.painted.borrow_mut();
        #[cfg(test)]
        {
            painted.bounds = bounds;
        }
        painted.items.clear();
        painted.marked = None;
        painted.thumbnails = frame.composition.is_some();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(c) = &frame.composition
                && let Some(ink) = crate::palette::output_background(self.background)
            {
                let origin = frame.origin
                    + point(
                        px(((f32::from(bounds.size.width) - c.width as f32) / 2.).round()),
                        px(((f32::from(bounds.size.height) - c.height as f32) / 2.).round()),
                    );
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(c.width as f32), px(c.height as f32))),
                    ink,
                ));
            }
            for ((index, rect), line) in frame.items.iter().zip(&labels.lines) {
                let visible = rect.intersect(&frame.clip);
                if visible.size.width <= px(0.) || visible.size.height < px(1.) {
                    continue;
                }
                let focused = self.paint_focus && self.focused == Some(*index);
                let mut plate = *rect;
                if frame.composition.is_some() {
                    let _ = window.paint_image(
                        *rect,
                        *rect,
                        Corners::default(),
                        self.images[*index].clone(),
                        0,
                        false,
                    );
                    plate = Bounds::new(
                        rect.origin + point(self.scale.px(4.), self.scale.px(4.)),
                        size(self.scale.px(16.), self.scale.px(16.)),
                    );
                    window.paint_quad(fill(plate, self.palette.surface).corner_radii(px(
                        crate::controls::control_radius(
                            self.palette.radius,
                            crate::controls::Radius::Small,
                        ),
                    )));
                } else if focused {
                    window.paint_quad(fill(
                        *rect,
                        self.palette.controls.fg.opacity(crate::controls::ROW_FOCUS),
                    ));
                }
                if focused {
                    let mut strip = *rect;
                    if frame.composition.is_some() {
                        strip.size.width = px(crate::controls::EDGE * 2.);
                        window.paint_quad(fill(strip, self.palette.surface));
                    }
                    strip.size.width = px(crate::controls::EDGE).min(rect.size.width);
                    window.paint_quad(fill(strip, self.palette.controls.focus));
                }
                let offset = if frame.composition.is_some() {
                    (plate.size.width - line.width) / 2.
                } else {
                    self.scale.px(8.)
                };
                let _ = line.paint(
                    plate.origin + point(offset, px(0.)),
                    plate.size.height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                let identity = if frame.composition.is_some() {
                    plate
                } else {
                    Bounds::new(
                        plate.origin + point(offset, px(0.)),
                        size(line.width.min(self.scale.px(36.)), rect.size.height),
                    )
                };
                if identity.intersect(&frame.clip) == identity && identity.right() <= rect.right() {
                    painted.items.push((*index, visible));
                    if focused {
                        painted.marked = Some(*index);
                    }
                }
            }
        });
    }
}
