use super::{ratio, Color, ThemeColors};

const GLASSY_MIN_ALPHA: u8 = 192;
const OPAQUE_ALPHA: u8 = u8::MAX;

/// Minimum contrast between the primary ink and each secondary ink.
pub const INK_HIERARCHY_CONTRAST: f64 = 1.25;

// Material.js's contrast envelope over white and black backdrops at Omarchy's blur brightness.
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub background: Color,
    pub surface: Color,
    pub foreground: Color,
    pub muted: Color,
    pub metadata: Color,
    pub blur_brightness: f64,
}

impl Material {
    pub fn from_colors(c: &ThemeColors, glassy: bool) -> Self {
        Self {
            background: c.background,
            surface: c.surface,
            foreground: c.foreground,
            muted: c.opaqueMuted,
            metadata: c.opaqueMetadata,
            blur_brightness: if glassy { 0.75 } else { 1.0 },
        }
    }

    /// The OEM blur transforms the white endpoint before the app composites its fills.
    pub fn backdrops(&self) -> [Color; 2] {
        [
            Color::rgb(
                self.blur_brightness,
                self.blur_brightness,
                self.blur_brightness,
            )
            .quantized(),
            Color::BLACK,
        ]
    }

    pub fn worst(&self, ink: Color, alpha: u8) -> f64 {
        self.worst_over_washes(ink, alpha, &[])
    }

    /// Contrast on the actual translucent plane, including its existing selection washes.
    fn worst_over_washes(&self, ink: Color, alpha: u8, washes: &[Color]) -> f64 {
        [self.background, self.surface]
            .into_iter()
            .flat_map(|plane| {
                self.backdrops().into_iter().flat_map(move |backdrop| {
                    let ground = plane.alpha(alpha as f64 / 255.).over(backdrop).quantized();
                    std::iter::once(ratio(ink, ground)).chain(
                        washes
                            .iter()
                            .map(move |wash| ratio(ink, wash.over(ground).quantized())),
                    )
                })
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn lift_over_washes(&self, ink: Color, alpha: u8, need: f64, washes: &[Color]) -> Color {
        let ground = self.limiting_ground(alpha, washes);
        Self::search(ink, self.toward(), |candidate| {
            self.contrast_toward(candidate, ground) >= need
        })
    }

    fn toward(&self) -> Color {
        if self.foreground.luminance() > self.background.luminance() {
            Color::WHITE
        } else {
            Color::BLACK
        }
    }

    fn search(from: Color, toward: Color, holds: impl Fn(Color) -> bool) -> Color {
        if holds(from) {
            return from;
        }
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.0;
            if holds(from.mix(toward, mid).quantized()) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let mut t = hi;
        while t <= 1.0 {
            let candidate = from.mix(toward, t).quantized();
            if holds(candidate) {
                return candidate;
            }
            t += 1.0 / 512.0;
        }
        toward
    }

    pub fn lift_ink(&self, ink: Color, alpha: u8, need: f64, quiet: Option<Color>) -> Color {
        Self::search(ink, self.toward(), |c| {
            self.worst(c, alpha) >= need
                && quiet
                    .map(|q| {
                        if self.toward() == Color::WHITE {
                            c.luminance() >= q.luminance()
                        } else {
                            c.luminance() <= q.luminance()
                        }
                    })
                    .unwrap_or(true)
        })
    }

    fn quieter(&self, ink: Color, primary: Color) -> bool {
        let less = if self.toward() == Color::WHITE {
            ink.luminance() < primary.luminance()
        } else {
            ink.luminance() > primary.luminance()
        };
        less && ratio(ink, primary) >= INK_HIERARCHY_CONTRAST
    }

    fn primary_holds(
        &self,
        ink: Color,
        alpha: u8,
        need: f64,
        muted: Color,
        metadata: Color,
    ) -> bool {
        self.worst(ink, alpha) >= need && self.quieter(muted, ink) && self.quieter(metadata, ink)
    }

    pub fn inks(&self, alpha: u8, need: f64) -> (Color, Color, Color) {
        let muted = self.lift_ink(self.muted, alpha, need, None);
        let mut metadata = self.lift_ink(self.metadata, alpha, need, None);
        let beyond = if self.toward() == Color::WHITE {
            metadata.luminance() >= self.foreground.luminance()
        } else {
            metadata.luminance() <= self.foreground.luminance()
        };
        if beyond {
            metadata = muted;
        }
        let primary = Self::search(self.foreground, self.toward(), |c| {
            self.primary_holds(c, alpha, need, muted, metadata)
        });
        (primary, muted, metadata)
    }

    pub fn floor(&self, need: f64) -> u8 {
        for a in GLASSY_MIN_ALPHA..OPAQUE_ALPHA {
            let (primary, muted, metadata) = self.inks(a, need);
            if self.primary_holds(primary, a, need, muted, metadata)
                && self.worst(muted, a) >= need
                && self.worst(metadata, a) >= need
            {
                return a;
            }
        }
        OPAQUE_ALPHA
    }

    fn limiting_ground(&self, alpha: u8, washes: &[Color]) -> f64 {
        let lighter = self.toward() == Color::WHITE;
        let [bright, dark] = self.backdrops();
        let backdrop = if lighter { bright } else { dark };
        let limit = if lighter { f64::max } else { f64::min };
        [self.background, self.surface]
            .into_iter()
            .flat_map(|plane| {
                let ground = plane.alpha(f64::from(alpha) / 255.).over(backdrop);
                std::iter::once(limit(ground.luminance(), ground.quantized().luminance())).chain(
                    washes.iter().map(move |wash| {
                        let composed = wash.over(ground);
                        let rounded = wash.over(ground.quantized()).quantized();
                        limit(composed.luminance(), rounded.luminance())
                    }),
                )
            })
            .fold(if lighter { 0. } else { 1. }, limit)
    }

    fn contrast_toward(&self, ink: Color, ground: f64) -> f64 {
        let (ink, ground) = (ink.luminance() + 0.05, ground + 0.05);
        if self.toward() == Color::WHITE {
            ink / ground
        } else {
            ground / ink
        }
    }

    pub fn inks_over_washes(
        &self,
        alpha: u8,
        need: f64,
        washes: &[Color],
    ) -> (Color, Color, Color) {
        let toward = self.toward();
        let away = if toward == Color::WHITE {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let ground = self.limiting_ground(alpha, washes);
        let reads = |ink| self.contrast_toward(ink, ground) >= need;
        let secondary = |ink| {
            let ink = Self::search(ink, toward, reads);
            if self.quieter(ink, toward) {
                ink
            } else {
                // Leave headroom for the primary even when the source secondary is already very strong.
                let quiet = Self::search(ink, away, |ink| self.quieter(ink, toward));
                if reads(quiet) {
                    quiet
                } else {
                    ink
                }
            }
        };
        let muted = secondary(self.muted);
        let metadata = secondary(self.metadata);
        let primary = Self::search(self.foreground, toward, |ink| {
            reads(ink) && self.quieter(muted, ink) && self.quieter(metadata, ink)
        });
        (primary, muted, metadata)
    }

    pub fn floor_over_washes(&self, need: f64, washes: &[Color]) -> u8 {
        for alpha in GLASSY_MIN_ALPHA..OPAQUE_ALPHA {
            let (primary, muted, metadata) = self.inks_over_washes(alpha, need, washes);
            let ground = self.limiting_ground(alpha, washes);
            if [primary, muted, metadata]
                .into_iter()
                .all(|ink| self.contrast_toward(ink, ground) >= need)
                && self.quieter(muted, primary)
                && self.quieter(metadata, primary)
            {
                return alpha;
            }
        }
        OPAQUE_ALPHA
    }

    // The caller chooses this path only when Glass.on && Glass.usesDefault.
    pub fn apply(&self, colors: &mut ThemeColors, alpha: u8) {
        let (fg, muted, metadata) = self.inks(alpha, 4.5);
        colors.foreground = fg;
        colors.muted = muted;
        colors.metadata = metadata;
        colors.foregroundBright = if ratio(colors.opaqueForegroundBright, colors.background)
            > ratio(fg, colors.background)
        {
            colors.opaqueForegroundBright
        } else {
            fg
        };
        colors.accent = self.lift_ink(colors.accent, alpha, 3.0, None);
        colors.mutedFrame = self.lift_ink(colors.opaqueMutedFrame, alpha, 3.0, None);
        colors.metadataFrame = self.lift_ink(colors.opaqueMetadataFrame, alpha, 3.0, None);
        colors.accentFrame = self.lift_ink(colors.opaqueAccentFrame, alpha, 3.0, None);
        colors.symlink = self.lift_ink(colors.opaqueSymlink, alpha, 4.5, None);
        colors.executable = self.lift_ink(colors.opaqueExecutable, alpha, 4.5, None);
        colors.error = self.lift_ink(colors.opaqueError, alpha, 4.5, Some(muted));
        colors.errorOnSurface = self.lift_ink(colors.opaqueErrorOnSurface, alpha, 4.5, Some(muted));
    }
}
