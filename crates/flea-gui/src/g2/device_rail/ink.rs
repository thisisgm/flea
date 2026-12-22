//! The card roles the unlock board draws with, filled from the inherited style until G0.5's theme tokens land.
use crate::list::Palette;
use gpui::Hsla;

#[derive(Clone, Copy, Debug)]
pub struct CardInk {
    pub(crate) controls: crate::controls::Colors,
    pub radius: f32,
    pub surface: Hsla,
    pub ground: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub frame: Hsla,
    pub accent_frame: Hsla,
    pub error: Hsla,
    pub rule: Hsla,
    pub wash: Hsla,
}

impl CardInk {
    /// Reads the resolved row palette, including independent muted, frame and error roles.
    pub fn inherited(palette: &Palette) -> Self {
        Self {
            controls: palette.controls,
            radius: crate::compositor::CORNER_DEFAULT,
            surface: palette.background,
            ground: palette.background,
            foreground: palette.foreground,
            muted: palette.muted,
            frame: palette.muted_frame,
            accent_frame: palette.accent_frame,
            error: palette.error,
            rule: palette.muted_frame.opacity(0.4),
            wash: palette.accent.opacity(0.14),
        }
    }

    pub(super) fn eye(self, field_focused: bool, focused: bool, disabled: bool) -> Hsla {
        if disabled {
            return self.controls.disabled_ink;
        }
        let (ground, _, _) = crate::controls::field_paint(self.controls, field_focused, false);
        let resting =
            crate::palette::on_ground(self.controls.control_ink, crate::palette::color(ground), 7.);
        crate::controls::password_eye_ink(self.controls, resting, focused)
    }
}
