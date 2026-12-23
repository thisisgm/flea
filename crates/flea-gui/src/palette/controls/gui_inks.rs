//! GUI ink floors, fitted after the shared parser so the token values stay faithful to their source.
use super::{contrast_on, contrasting, ink_on};
use crate::palette::{color, role, Theme};
use flea::theme::{ratio, Color};
use gpui::Hsla;

// Link and program names clear the 5.55 captions beside them on every resting row ground.
pub(in crate::palette) const SEMANTIC_NAME_RATIO: f64 = 6.0;

fn fit(ink: Hsla, grounds: &[Color], floor: f64) -> Hsla {
    let seed = color(ink).quantized();
    if contrast_on(seed, grounds) >= floor {
        return ink;
    }
    role(ink_on(seed, contrasting(grounds[0]), grounds, floor))
}

impl Theme {
    pub(in crate::palette) fn fit_gui_inks(&mut self) {
        let bg = color(self.background).quantized();
        let surface = color(self.surface).quantized();
        // Split-mode custom themes need separate card and listing inks.
        if contrasting(bg) != contrasting(surface) {
            return;
        }
        self.foreground = fit(self.foreground, &[bg, surface], 8.65);
        let row = |base: Color| base.mix(color(self.foreground), 0.08).quantized();
        let grounds = [bg, surface, row(bg), row(surface)];
        self.foreground_bright = fit(self.foreground_bright, &grounds, 7.05);
        // The cursor row's name is the bright ink, so it never falls below the row's own foreground.
        let strength = |ink: Hsla| contrast_on(color(ink).quantized(), &grounds);
        if strength(self.foreground_bright) < strength(self.foreground) {
            self.foreground_bright = self.foreground;
        }
        self.muted = fit(self.muted, &grounds, 5.55);
        // Fitting captions can raise the contrast floor for semantic error ink.
        let muted = color(self.muted).quantized();
        self.error = fit(self.error, &[bg], 4.5_f64.max(ratio(muted, bg)));
        self.error_on_surface = fit(
            self.error_on_surface,
            &[surface],
            4.5_f64.max(ratio(muted, surface)),
        );
        self.metadata = fit(self.metadata, &grounds, 5.55);
        self.metadata_frame = fit(self.metadata_frame, &grounds, 5.55);
        self.symlink = fit(self.symlink, &grounds, SEMANTIC_NAME_RATIO);
        self.executable = fit(self.executable, &grounds, SEMANTIC_NAME_RATIO);
        self.muted_frame = fit(self.muted_frame, &grounds, 3.55);
        self.accent_frame = fit(self.accent_frame, &grounds, 3.55);
    }

    /// Desktop palettes carry their own chrome grounds and skip the fit above. A split desktop, such as a light
    /// listing beside a dark rail, fits the listing's polarity so the names keep their hue.
    pub(in crate::palette) fn fit_semantic_names(&mut self, listing: Color, others: &[Color]) {
        let mut grounds = vec![listing];
        let same = |ground: &&Color| contrasting(**ground) == contrasting(listing);
        grounds.extend(others.iter().filter(same));
        for ink in [&mut self.symlink, &mut self.executable] {
            *ink = fit(*ink, &grounds, SEMANTIC_NAME_RATIO);
        }
    }
}

#[cfg(test)]
#[path = "gui_inks_tests.rs"]
mod tests;
