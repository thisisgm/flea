//! One selection recipe per frame. The cursor edge and the file marks keep their own roles.
use super::{color, role, BACKDROP_LIMITS, NAME_CONTRAST};
use crate::{list, window::glass::producers};
use flea::theme::{ensure_ratio, ratio};
use gpui::{fill, point, px, size, App, Bounds, Hsla, Pixels, Point, Window};

// Leave room for device-channel rounding when translucent quads blend.
const TARGET: f64 = NAME_CONTRAST + 0.1;
const FRAME_TARGET: f64 = 3.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Selection {
    pub fill: Hsla,
    pub ink: Hsla,
    pub matched: Hsla,
    pub icon: Hsla,
    pub cut_icon: Hsla,
}

impl Selection {
    pub fn new(foreground: Hsla, accent: Hsla) -> Self {
        Self {
            fill: foreground.opacity(list::MARK_FILL),
            ink: foreground,
            matched: accent.opacity(list::MATCH_WASH),
            icon: foreground,
            cut_icon: foreground.opacity(list::CUT_DIM),
        }
    }

    pub fn for_window(mut self, background: Hsla, window: &Window, cx: &App) -> Self {
        let plane = producers::color(producers::Producer::Listing, background, window, cx);
        if let Some(marks) = producers::row_marks(background, self.ink, window, cx) {
            self.icon = marks.active;
        }
        self.fill = producers::marked_wash(self.fill, window, cx);
        self.ink = producers::text_ink(self.ink, window, cx);
        let key = (self, plane);
        if let Some((seen, selection)) = LAST.get() {
            if seen == key {
                return selection;
            }
        }
        let selection = self.resolve(plane);
        LAST.set(Some((key, selection)));
        selection
    }

    fn resolve(mut self, mut plane: Hsla) -> Self {
        let base = color(plane);
        let fill = color(self.fill);
        // Include both endpoints even for manually lowered opacity and unblurred windows.
        let [black, white] = BACKDROP_LIMITS;
        let grounds =
            BACKDROP_LIMITS.map(|backdrop| fill.over(base.over(backdrop).quantized()).quantized());
        let original = color(self.ink).alpha(1.).quantized();
        let [dark, light] = grounds;
        let limiting = if original.luminance() > light.luminance() {
            light
        } else {
            dark
        };
        let ink = ensure_ratio(original, limiting, TARGET);
        if plane.a < 1.
            && (grounds.iter().any(|&ground| ratio(ink, ground) < TARGET)
                || (dark.luminance()..=light.luminance()).contains(&ink.luminance()))
        {
            // The lifted ink cannot cover this range. Flatten only the selected plate.
            self.fill = role(fill.over(base).quantized());
            plane.a = 1.;
            return self.resolve(plane);
        }
        if ink != original || self.ink.a != 1. {
            self.ink = role(ink);
        }
        self.icon = frame_ink(self.icon, grounds).unwrap_or(self.ink);
        // Keep the cut treatment as faint as the selected plate permits.
        self.cut_icon = (0..=9)
            .map(|step| {
                self.ink
                    .opacity((list::CUT_DIM + 0.05 * step as f32).min(1.))
            })
            .find(|&candidate| clears(candidate, grounds))
            .unwrap_or(self.ink);
        // A search hit can add a second wash over the selected name. Reverse the
        // wash toward the contrasting endpoint when the accent would obscure it.
        if grounds
            .iter()
            .any(|&ground| ratio(ink, color(self.matched).over(ground).quantized()) < TARGET)
        {
            let toward = if ink.luminance() > light.luminance() {
                black
            } else {
                white
            };
            self.matched = role(toward).opacity(list::MATCH_WASH);
        }
        self
    }

    pub fn file_icon(self, cut: bool) -> Hsla {
        if cut {
            self.cut_icon
        } else {
            self.icon
        }
    }

    /// Dual overlays a two-pixel pane stripe. Leave one pixel between the two strokes.
    pub fn cursor_inset(dual: bool) -> Pixels {
        px(if dual { 3. } else { 0. })
    }

    /// GPUI mirrors the leading gutter together with the painted row or tile.
    pub fn marker(self, origin: Point<Pixels>, pad: f32, band: f32, window: &mut Window) {
        let side = (pad / 3.).floor().clamp(3., 5.);
        // Leave the double-width high-contrast cursor clear at small text sizes.
        let x = (pad - side - (pad / 7.).round()).max(8.).min(pad - side);
        let y = ((band - side) / 2.).floor();
        self.square(origin + point(px(x), px(y)), side, window);
    }

    pub fn square(self, at: Point<Pixels>, side: f32, window: &mut Window) {
        window.paint_quad(fill(Bounds::new(at, size(px(side), px(side))), self.ink));
    }

    pub fn paint_row(
        plane: Hsla,
        bounds: Bounds<Pixels>,
        wash: Hsla,
        stroke: Option<(Bounds<Pixels>, Hsla)>,
        window: &mut Window,
    ) {
        if let Some((at, edge)) = stroke {
            let (wash, edge) = Self::stroke(plane, wash, edge);
            window.paint_quad(fill(bounds, wash));
            window.paint_quad(fill(at, edge));
        } else {
            window.paint_quad(fill(bounds, wash));
        }
    }

    /// Resolve a cursor against its actual plate. At extreme user transparency
    /// the two backdrops may require opposite inks. Pin just that cursor wash.
    pub fn stroke(plane: Hsla, wash: Hsla, edge: Hsla) -> (Hsla, Hsla) {
        let key = (plane, wash, edge);
        if let Some((seen, result)) = STROKE.get() {
            if seen == key {
                return result;
            }
        }
        let base = color(plane);
        let grounds = BACKDROP_LIMITS.map(|backdrop| {
            color(wash)
                .over(base.over(backdrop).quantized())
                .quantized()
        });
        let result = if let Some(ink) = frame_ink(edge, grounds) {
            (wash, ink)
        } else {
            let fixed = color(wash).over(base).quantized();
            (
                role(fixed),
                role(ensure_ratio(color(edge).alpha(1.), fixed, FRAME_TARGET)),
            )
        };
        STROKE.set(Some((key, result)));
        result
    }
}

type Grounds = [flea::theme::Color; 2];

fn clears(ink: Hsla, [dark, light]: Grounds) -> bool {
    let ink = color(ink).quantized();
    let luminance = ink.luminance();
    !(dark.luminance()..=light.luminance()).contains(&luminance)
        && [dark, light]
            .into_iter()
            .all(|ground| ratio(ink.over(ground).quantized(), ground) >= FRAME_TARGET)
}

fn frame_ink(ink: Hsla, grounds: Grounds) -> Option<Hsla> {
    if clears(ink, grounds) {
        return Some(ink);
    }
    grounds
        .into_iter()
        .map(|ground| {
            role(ensure_ratio(
                color(ink).alpha(1.).quantized(),
                ground,
                FRAME_TARGET,
            ))
        })
        .find(|&candidate| clears(candidate, grounds))
}

type Cached = ((Selection, Hsla), Selection);
type Stroke = ((Hsla, Hsla, Hsla), (Hsla, Hsla));
thread_local! {
    static LAST: std::cell::Cell<Option<Cached>> = const { std::cell::Cell::new(None) };
    static STROKE: std::cell::Cell<Option<Stroke>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
