use super::PdfSelection;
use crate::g2::doc_preview::{poppler::Rectangle, selection::input::PDF_SELECTION};
use gpui::{fill, point, px, Bounds, ContentMask, Hsla, Pixels, Window};
use std::collections::{BTreeSet, VecDeque};

pub(super) const PAGES: usize = 8;
pub(super) const BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Geometry(VecDeque<(usize, PageGeometry)>);

pub(super) enum Admission {
    Stored,
    Deferred,
    Oversized,
}

pub(super) struct PageGeometry {
    points: (f64, f64),
    boxes: Vec<Rectangle>,
}

impl Geometry {
    pub(super) fn get(&self, page: usize) -> Option<&PageGeometry> {
        self.0
            .iter()
            .find(|(id, _)| *id == page)
            .map(|(_, geometry)| geometry)
    }

    pub(super) fn contains(&self, page: usize) -> bool {
        self.get(page).is_some()
    }

    pub(super) fn insert(
        &mut self,
        page: usize,
        points: (f64, f64),
        boxes: Vec<Rectangle>,
        visible: impl Fn(usize) -> bool,
        mut defer_drawn: Option<&mut BTreeSet<usize>>,
    ) -> Admission {
        if boxes.capacity() > BYTES / size_of::<Rectangle>() {
            return Admission::Oversized;
        }
        self.retain(|id| id != page);
        while self.0.len() >= PAGES
            || self.bytes() + boxes.capacity() * size_of::<Rectangle>() > BYTES
        {
            if let Some(stale) = self.0.iter().position(|(id, _)| !visible(*id)) {
                self.0.remove(stale);
            } else if let Some(deferred) = defer_drawn.as_mut() {
                if let Some((id, _)) = self.0.pop_front() {
                    deferred.insert(id);
                }
            } else {
                return Admission::Deferred;
            }
        }
        self.0.push_back((page, PageGeometry { points, boxes }));
        Admission::Stored
    }

    pub(super) fn retain(&mut self, mut keep: impl FnMut(usize) -> bool) {
        self.0.retain(|(page, _)| keep(*page));
    }

    pub(super) fn bytes(&self) -> usize {
        self.0
            .iter()
            .map(|(_, g)| g.boxes.capacity() * size_of::<Rectangle>())
            .sum()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(super) fn rect_on_page(
    page: Bounds<Pixels>,
    points: (f64, f64),
    rect: Rectangle,
) -> Option<Bounds<Pixels>> {
    let Rectangle { x1, y1, x2, y2 } = rect;
    if ![x1, y1, x2, y2].into_iter().all(f64::is_finite) {
        return None;
    }
    let x =
        |value: f64| page.left() + page.size.width * (value.clamp(0., points.0) / points.0) as f32;
    let y =
        |value: f64| page.top() + page.size.height * (value.clamp(0., points.1) / points.1) as f32;
    let bounds = Bounds::from_corners(
        point(x(x1.min(x2)), y(y1.min(y2))),
        point(x(x1.max(x2)), y(y1.max(y2))),
    );
    (bounds.size.width > px(0.) && bounds.size.height > px(0.)).then_some(bounds)
}

impl PageGeometry {
    pub(super) fn characters<'a>(
        &'a self,
        text: &'a str,
        rect: Bounds<Pixels>,
    ) -> impl Iterator<Item = (usize, usize, Bounds<Pixels>)> + 'a {
        text.char_indices()
            .zip(&self.boxes)
            .filter_map(move |((byte, ch), &bounds)| {
                Some((
                    byte,
                    byte + ch.len_utf8(),
                    rect_on_page(rect, self.points, bounds)?,
                ))
            })
    }
}

impl PdfSelection {
    pub(in crate::g2::doc_preview) fn clear(&mut self) {
        self.selection.clear();
        self.pages = Geometry::default();
        self.requested.clear();
        self.next_page = None;
        self.copy_bytes = 0;
        self.copy_limited = None;
        self.visible_geometry = [None; PAGES];
        self.drawn_geometry = [None; PAGES];
        self.deferred_geometry.clear();
        self.oversized_geometry.clear();
        self.press = None;
        self.replay = None;
        self.stationary_press = None;
    }

    pub(super) fn keep_geometry_text(&mut self) {
        self.selection
            .chunks
            .retain(|page, _| self.pages.contains(*page));
        self.copy_bytes = self
            .selection
            .chunks
            .values()
            .map(|chunk| chunk.raw.capacity())
            .sum();
    }

    pub(in crate::g2::doc_preview) fn paint(
        &self,
        page: usize,
        rect: Bounds<Pixels>,
        accent: Hsla,
        window: &mut Window,
    ) {
        if let Some(bands) = self.highlight_bands(page, rect) {
            window.with_content_mask(
                Some(ContentMask {
                    bounds: rect.intersect(&self.frame),
                }),
                |window| {
                    for band in bands {
                        window.paint_quad(fill(band, accent.opacity(PDF_SELECTION)));
                        // Page pixels are unknown. Pair the accent with its own contrasting rule.
                        let hair = px(1. / window.scale_factor());
                        if band.size.height >= hair * 4. {
                            let mut line = band;
                            line.size.height = hair;
                            line.origin.y = window.pixel_snap(band.bottom() - hair * 2.);
                            window.paint_quad(fill(line, accent));
                            line.origin.y += hair;
                            window.paint_quad(fill(
                                line,
                                crate::palette::control_ink(accent, accent),
                            ));
                        }
                    }
                },
            );
        }
    }

    pub(super) fn highlight_bands(
        &self,
        page: usize,
        rect: Bounds<Pixels>,
    ) -> Option<impl Iterator<Item = Bounds<Pixels>> + '_> {
        let (Some(range), Some(geometry), Some(text)) = (
            self.selection.range(),
            self.pages.get(page),
            self.selection.chunks.get(&page),
        ) else {
            return None;
        };
        if page < range.start.chunk || page > range.end.chunk {
            return None;
        }
        let from = if page == range.start.chunk {
            range.start.byte
        } else {
            0
        };
        let to = if page == range.end.chunk {
            range.end.byte
        } else {
            usize::MAX
        };
        let selected = geometry
            .characters(&text.raw, rect)
            .filter_map(move |(start, end, bounds)| (start < to && from < end).then_some(bounds));
        Some(line_bands(selected))
    }
}

fn line_bands(
    mut glyphs: impl Iterator<Item = Bounds<Pixels>>,
) -> impl Iterator<Item = Bounds<Pixels>> {
    let mut current = glyphs.next();
    std::iter::from_fn(move || {
        let mut run = current.take()?;
        let mut previous = run;
        for glyph in glyphs.by_ref() {
            let overlap = previous.bottom().min(glyph.bottom()) - previous.top().max(glyph.top());
            let gap = (glyph.left() - run.right()).max(run.left() - glyph.right());
            if overlap >= previous.size.height.min(glyph.size.height) * 0.5
                && gap <= glyph.size.height * 0.5
            {
                run = run.union(&glyph);
                previous = glyph;
            } else {
                current = Some(glyph);
                break;
            }
        }
        Some(run)
    })
}

#[test]
fn r2_pdf_geometry_evicts_by_pages_and_bytes_and_coalesces_line_runs() {
    let bounds = Rectangle {
        x1: 1.,
        y1: 1.,
        x2: 2.,
        y2: 3.,
    };
    let mut pages = Geometry::default();
    for page in 0..=PAGES {
        pages.insert(page, (10., 10.), vec![bounds; 1], |_| false, None);
    }
    assert_eq!(pages.len(), PAGES);
    assert!(!pages.contains(0));
    pages.insert(
        PAGES + 1,
        (10., 10.),
        vec![bounds; BYTES / size_of::<Rectangle>()],
        |_| false,
        None,
    );
    assert_eq!(pages.len(), 1);
    assert_eq!(pages.bytes(), BYTES);
    let rect = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), gpui::size(px(2.), px(8.)));
    let first = rect(1., 0.);
    let second = rect(3., 0.);
    let third = rect(1., 10.);
    let fourth = rect(30., 10.);
    assert_eq!(
        line_bands([first, second, third, fourth].into_iter()).collect::<Vec<_>>(),
        [first.union(&second), third, fourth]
    );
}

#[test]
fn r3_pdf_geometry_preserves_drawn_pages_under_byte_pressure() {
    let bounds = Rectangle {
        x1: 1.,
        y1: 1.,
        x2: 2.,
        y2: 2.,
    };
    let cap = BYTES / size_of::<Rectangle>();
    let mut pages = Geometry::default();
    for page in 0..PAGES {
        pages.insert(page, (10., 10.), vec![bounds; cap / PAGES], |_| false, None);
    }
    let drawn = |page| page == 0 || page == PAGES;
    pages.insert(PAGES, (10., 10.), vec![bounds; cap / 2], drawn, None);
    assert!(pages.contains(0) && pages.contains(PAGES));
    assert!(!pages.contains(1));
    assert!(pages.bytes() <= BYTES);
}
