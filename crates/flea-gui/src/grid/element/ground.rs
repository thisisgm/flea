//! Shared tile geometry and ground ink, including a chooser whose entry holds focus.
use super::{Drawn, GridState, Ink};
use crate::{grid::geometry::Rect, list::Palette, palette::Theme};
use gpui::{point, px, size, Bounds, GlyphRun, Hsla, Pixels, TextRun, Window};

pub(in crate::grid::element) fn bounds_of(
    origin: gpui::Point<Pixels>,
    rect: Rect,
) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(rect.x), origin.y + px(rect.y)),
        size(px(rect.width), px(rect.height)),
    )
}

pub(super) fn label_run(text: &str, state: &GridState, size: Pixels, window: &Window) -> GlyphRun {
    let run = TextRun {
        len: text.len(),
        font: state.font.clone(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    GlyphRun::new(window.text_system().layout_line(text, size, &[run], None))
}

// A run's baseline inside a fixed-height caption line, centred on the line box.
pub(in super::super) fn baseline(
    run: &GlyphRun,
    top: Pixels,
    line: f32,
    window: &Window,
) -> Pixels {
    let layout = run.line();
    window.pixel_snap(top + (px(line) - layout.ascent - layout.descent) / 2. + layout.ascent)
}

// Both grid boards place the caption ink two pixels below the natural font top.
pub(super) fn caption_baseline(run: &GlyphRun, top: Pixels, window: &Window) -> Pixels {
    const TEXT_TOP: f32 = 2.;
    window.pixel_snap(top + px(TEXT_TOP) + run.line().ascent)
}

#[cfg(test)]
#[path = "caption_tests.rs"]
mod tests;

// The tile's own ground: the plate it sits on over the pane, which a cut picture fades toward.
pub(super) fn plate(drawn: &Drawn, ink: &Ink, focused: bool) -> Option<Hsla> {
    if drawn.selected {
        Some(ink.selection.fill)
    } else if drawn.cursor {
        Some(crate::controls::cursor_wash(ink.foreground, focused))
    } else if drawn.hovered && ink.hover_wash {
        Some(ink.foreground.opacity(super::HOVER))
    } else if drawn.jump_hit && drawn.drop.is_none() {
        Some(ink.accent.opacity(crate::list::JUMP_ROW_WASH))
    } else {
        None
    }
}

pub(super) fn paint_ground(
    frame: Bounds<Pixels>,
    drawn: &Drawn,
    ink: &Ink,
    (focused, cursor_edge): (bool, bool),
    plane: Hsla,
    corner: f32,
    window: &mut Window,
) {
    let Some(ground) = plate(drawn, ink, focused) else {
        return;
    };
    if cursor_edge {
        crate::controls::paint_cursor(frame, plane, ground, ink.controls, focused, corner, window);
    } else {
        crate::controls::paint_plate(frame, ground, corner, window);
    }
}

impl Ink {
    #[cfg(test)]
    pub fn inherited(style: &gpui::TextStyle, theme: Theme) -> Self {
        // The list's roles, as its own tiles draw them: the theme sets the ground, never an inverted literal.
        Self::from_list(&Palette::inherited(style, theme))
    }

    fn from_list(base: &Palette) -> Self {
        Self {
            background: base.background,
            foreground: base.foreground,
            muted: base.muted,
            muted_frame: base.muted_frame,
            accent: base.accent,
            accent_frame: base.accent_frame,
            selection: base.selection,
            controls: base.controls,
            symlink: base.symlink,
            executable: base.executable,
            hover_wash: false,
        }
    }

    pub(super) fn name(
        &self,
        row: Option<&flea::protocol::RowFacts>,
        drawn: &super::Drawn,
        focused: bool,
        window: &Window,
        cx: &gpui::App,
    ) -> Hsla {
        use crate::{row::NameInk, window::glass::producers};

        if drawn.selected {
            return self.selection.ink;
        }
        if drawn.cursor && focused {
            let (bright, foreground) = (self.controls.bright, self.foreground);
            return producers::cursor_name(bright, foreground, window, cx);
        }
        let lit = drawn.cursor || drawn.drop.is_some() || (drawn.hovered && self.hover_wash);
        let rest = row.map_or(NameInk::Foreground, crate::row::name_ink);
        let ink = match rest {
            _ if lit => self.foreground,
            NameInk::Hidden => {
                return producers::listing_hidden_name(self.muted, self.background, window, cx)
            }
            NameInk::Symlink => return self.symlink,
            NameInk::Executable => return self.executable,
            NameInk::Foreground => self.foreground,
        };
        producers::text_ink(ink, window, cx)
    }

    /// The window's roles and Settings > View > Highlight on hover, read once per frame in prepaint.
    pub(super) fn for_window(window: &Window, cx: &gpui::App, fill: Option<Hsla>) -> Self {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let base = Palette::inherited(&window.text_style(), theme);
        let mut ink = Self::from_list(&base);
        // Lifted by role: two roles can share one colour, which a lookup by colour cannot tell apart.
        let lifted = base.text_inks(window, cx);
        (ink.symlink, ink.executable) = (lifted.symlink, lifted.executable);
        ink.hover_wash = crate::list::hover_wash::HoverWash::on(cx);
        if let Some(fill) = fill {
            ink.selection.fill = fill;
            ink.selection = ink.selection.for_window(ink.background, window, cx);
        } else {
            ink.selection = crate::palette::Selection::for_list(&base, window, cx);
        }
        ink
    }
}
