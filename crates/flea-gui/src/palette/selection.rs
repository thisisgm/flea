//! One selection recipe per frame. The cursor edge and the file marks keep their own roles.
use super::{color, role, BACKDROP_LIMITS, NAME_CONTRAST};
use crate::{list, window::glass::producers};
use flea::theme::{ensure_ratio, ratio};
use gpui::{fill, App, Bounds, Hsla, Pixels, Window};
use std::cell::RefCell;

// Leave room for device-channel rounding when translucent quads blend.
pub(crate) const TARGET: f64 = NAME_CONTRAST + 0.1;
// AAA headroom keeps selected names and icons readable through compositor glass and thin strokes.
const SELECTED_TARGET: f64 = 7.6;
const FRAME_TARGET: f64 = 3.55;
const ICON_CONTRAST: f64 = 3.55;
const CUT_OPACITY_STEPS: u8 = 9;
const CUT_OPACITY_STEP: f32 = 0.05;
const MIN_PLATE_CONTRAST: f64 = 1.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Selection {
    pub fill: Hsla,
    pub ink: Hsla,
    pub matched: Hsla,
    pub icon: Hsla,
    pub cut_icon: Hsla,
    /// A selected link's target: quieter than its name, still readable text.
    pub quiet: Hsla,
    pub(crate) custom: bool,
}

impl Selection {
    pub fn new(foreground: Hsla, accent: Hsla) -> Self {
        Self {
            fill: foreground.opacity(list::MARK_FILL),
            ink: foreground,
            matched: accent.opacity(list::MATCH_WASH),
            icon: foreground,
            cut_icon: foreground.opacity(list::CUT_DIM),
            quiet: foreground,
            custom: false,
        }
    }

    /// The theme's marked plate, with its selection ink where the row keeps the theme's own text.
    pub fn themed(mut self, theme: &super::Theme, foreground: Hsla) -> Self {
        self.fill = theme.marked;
        self.custom = theme.selection_overridden;
        if let Some(ink) = theme.marked_ink.filter(|_| foreground == theme.foreground) {
            self.ink = ink;
            self.icon = ink;
            self.cut_icon = ink.opacity(list::CUT_DIM);
        }
        self
    }

    pub fn for_list(palette: &list::Palette, window: &Window, cx: &App) -> Self {
        let accent_fill = palette.accent.opacity(crate::controls::MARK);
        let ground = color(palette.background).alpha(1.).quantized();
        let plate = color(accent_fill).over(ground).quantized();
        let indistinguishable = ratio(plate, ground) < MIN_PLATE_CONTRAST;
        let selection = if palette.selection.custom {
            palette.selection
        } else if indistinguishable {
            let mut fallback = Self::new(palette.foreground, palette.accent);
            fallback.fill = palette.foreground.opacity(list::MARK_FILL);
            fallback.custom = true;
            fallback
        } else {
            let mut default = Self::new(palette.controls.bright, palette.accent);
            default.fill = accent_fill;
            default
        };
        let mut selection = selection.for_window(palette.background, window, cx);
        let plane = producers::color(producers::Producer::Listing, palette.background, window, cx);
        // Keep the marked plate stable as keyboard focus crosses its row.
        selection.fill =
            crate::controls::backed_wash(plane, selection.fill, palette.controls.focus);
        selection
    }

    pub fn for_window(mut self, background: Hsla, window: &Window, cx: &App) -> Self {
        let plane = producers::color(producers::Producer::Listing, background, window, cx);
        if let Some(marks) = producers::row_marks(background, self.ink, window, cx) {
            self.icon = marks.active;
        }
        self.fill = producers::marked_wash(self.fill, window, cx);
        self.ink = producers::text_ink(self.ink, window, cx);
        let high_contrast = cx
            .try_global::<super::Theme>()
            .is_some_and(|theme| theme.high_contrast);
        let key = (self, plane, high_contrast);
        if let Some((seen, selection)) = LAST.get()
            && seen == key
        {
            return selection;
        }
        if high_contrast {
            // Keep the normal wash where it already separates the row from both backdrops.
            let base = color(plane);
            let grounds = BACKDROP_LIMITS.map(|backdrop| base.over(backdrop).quantized());
            if !clears(self.fill, grounds) {
                let plate = color(self.fill).over(base.alpha(1.)).quantized();
                self.fill = frame_ink(role(plate), grounds)
                    .unwrap_or_else(|| role(ensure_ratio(plate, base.alpha(1.), FRAME_TARGET)));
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
        let ink = ensure_ratio(original, limiting, SELECTED_TARGET);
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
        self.quiet = quiet_ink(self.ink, grounds);
        // A selected glyph reads like its name, never as grey on a grey plate.
        if !reads(self.icon, grounds) {
            self.icon = self.ink;
        }
        // Keep the cut treatment as faint as the selected plate permits.
        self.cut_icon = cut_ink(self.ink, grounds);
        // Reverse the search wash toward the contrasting endpoint if it would obscure selected ink.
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

    /// Resolve the cursor edge on its plate and flatten the wash if backdrops need opposite inks.
    pub fn stroke(plane: Hsla, wash: Hsla, edge: Hsla) -> (Hsla, Hsla) {
        let key = (plane, wash, edge);
        STROKE.with_borrow_mut(|cache| {
            cache.get_or_insert(key, || {
                let base = color(plane);
                let grounds = BACKDROP_LIMITS.map(|backdrop| {
                    color(wash)
                        .over(base.over(backdrop).quantized())
                        .quantized()
                });
                if let Some(ink) = frame_ink(edge, grounds) {
                    (wash, ink)
                } else {
                    let fixed = color(wash).over(base).quantized();
                    (
                        role(fixed),
                        role(ensure_ratio(color(edge).alpha(1.), fixed, FRAME_TARGET)),
                    )
                }
            })
        })
    }
}

type Grounds = [flea::theme::Color; 2];

fn cut_ink(ink: Hsla, grounds: Grounds) -> Hsla {
    (0..=CUT_OPACITY_STEPS)
        .map(|step| ink.opacity((list::CUT_DIM + CUT_OPACITY_STEP * f32::from(step)).min(1.)))
        .find(|&candidate| clears(candidate, grounds))
        .unwrap_or(ink)
}

fn quiet_ink(ink: Hsla, grounds: Grounds) -> Hsla {
    const FAINTEST: f32 = 0.7;
    const STEP: f32 = 0.05;
    const STEPS: u8 = 5;
    let reads = |candidate: Hsla| {
        grounds
            .into_iter()
            .all(|ground| ratio(color(candidate).over(ground).quantized(), ground) >= TARGET)
    };
    (0..=STEPS)
        .map(|step| ink.opacity(FAINTEST + STEP * f32::from(step)))
        .find(|&candidate| reads(candidate))
        .unwrap_or(ink)
}

/// A row painter's grounds, used to look up icon contrast across paints.
pub(crate) struct RowIcons {
    plane: Hsla,
    surface: Hsla,
}

#[derive(Clone, Copy, PartialEq)]
struct IconKey {
    ink: Hsla,
    wash: Option<Hsla>,
    overlay: Option<Hsla>,
}

impl RowIcons {
    pub fn new(plane: Hsla, surface: Hsla) -> Self {
        Self { plane, surface }
    }

    pub fn on(&mut self, ink: Hsla, wash: Option<Hsla>, overlay: Option<Hsla>) -> Hsla {
        let key = IconKey { ink, wash, overlay };
        ROW_ICONS.with_borrow_mut(|cache| {
            cache.get_or_insert((self.plane, self.surface, key), || self.resolve(key))
        })
    }

    fn resolve(&self, IconKey { ink, wash, overlay }: IconKey) -> Hsla {
        // Grid can draw a drop wash over a hovered tile. Round each layer as painted.
        let composite = |base| {
            [wash, overlay]
                .into_iter()
                .flatten()
                .fold(base, |ground, layer| color(layer).over(ground).quantized())
        };
        let base = color(self.plane);
        let mut grounds =
            BACKDROP_LIMITS.map(|backdrop| composite(base.over(backdrop).quantized()));
        // Bound cut dimming by the darkest and lightest listing and surface endpoints.
        if ink.a < 1. && self.plane.a < 1. {
            let surface = color(self.surface).alpha(base.a);
            for backdrop in BACKDROP_LIMITS {
                let ground = composite(surface.over(backdrop).quantized());
                if ground.luminance() < grounds[0].luminance() {
                    grounds[0] = ground;
                }
                if ground.luminance() > grounds[1].luminance() {
                    grounds[1] = ground;
                }
            }
        }
        if self.plane.a == 1.
            && wash.is_none()
            && overlay.is_none()
            && ink.a == 1.
            && ratio(color(ink).quantized(), grounds[0]) >= ICON_CONTRAST
        {
            return ink;
        }
        let mut opaque = ink;
        opaque.a = 1.;
        let Some(resolved) = frame_ink(opaque, grounds) else {
            // Keep a solid glyph in the theme polarity if glass spans both contrast polarities.
            let fixed = composite(base.alpha(1.).quantized());
            return role(ensure_ratio(color(opaque), fixed, FRAME_TARGET));
        };
        if ink.a < 1. {
            cut_ink(resolved, grounds)
        } else {
            resolved
        }
    }
}

fn clears(ink: Hsla, [dark, light]: Grounds) -> bool {
    let ink = color(ink).quantized();
    let luminance = ink.luminance();
    !(dark.luminance()..=light.luminance()).contains(&luminance)
        && [dark, light]
            .into_iter()
            .all(|ground| ratio(ink.over(ground).quantized(), ground) >= FRAME_TARGET)
}

fn reads(ink: Hsla, grounds: Grounds) -> bool {
    let solid = color(ink).quantized();
    clears(ink, grounds)
        && grounds
            .into_iter()
            .all(|ground| ratio(solid.over(ground).quantized(), ground) >= SELECTED_TARGET)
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

struct PaintCache<K, V, const N: usize> {
    entries: [Option<(K, V)>; N],
    next: usize,
}

impl<K: Copy + PartialEq, V: Copy, const N: usize> PaintCache<K, V, N> {
    const fn new() -> Self {
        Self {
            entries: [None; N],
            next: 0,
        }
    }

    fn get_or_insert(&mut self, key: K, value: impl FnOnce() -> V) -> V {
        if let Some((_, value)) = self.entries.iter().flatten().find(|(seen, _)| *seen == key) {
            return *value;
        }
        let value = value();
        self.entries[self.next] = Some((key, value));
        self.next = (self.next + 1) % N;
        value
    }
}

type Cached = ((Selection, Hsla, bool), Selection);
const STROKE_CACHE_CAPACITY: usize = 8;
const ICON_CACHE_CAPACITY: usize = 64;
type Strokes = PaintCache<(Hsla, Hsla, Hsla), (Hsla, Hsla), STROKE_CACHE_CAPACITY>;
type Icons = PaintCache<(Hsla, Hsla, IconKey), Hsla, ICON_CACHE_CAPACITY>;
thread_local! {
    static LAST: std::cell::Cell<Option<Cached>> = const { std::cell::Cell::new(None) };
    static STROKE: RefCell<Strokes> = const { RefCell::new(PaintCache::new()) };
    static ROW_ICONS: RefCell<Icons> = const { RefCell::new(PaintCache::new()) };
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "selection_theme_tests.rs"]
mod theme_tests;
