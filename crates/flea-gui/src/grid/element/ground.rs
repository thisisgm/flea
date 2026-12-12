//! Shared tile geometry and ground ink, including a chooser whose entry holds focus.
use super::{Drawn, GridState, Ink};
use crate::{
    grid::geometry::Rect,
    list::Palette,
    palette::{Selection, Theme},
};
use gpui::{
    fill, outline, point, px, size, BorderStyle, Bounds, GlyphRun, Hsla, Pixels, TextRun,
    TextStyle, Window,
};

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
pub(super) fn baseline(run: &GlyphRun, top: Pixels, line: f32, window: &Window) -> Pixels {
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
        Some(if focused {
            ink.accent.opacity(super::CURSOR_WASH)
        } else {
            ink.foreground.opacity(super::CURSOR_WASH)
        })
    } else if drawn.hovered && ink.hover_wash {
        Some(ink.foreground.opacity(super::HOVER))
    } else {
        None
    }
}

pub(super) fn paint_ground(
    frame: Bounds<Pixels>,
    drawn: &Drawn,
    ink: &Ink,
    focused: bool,
    plane: Option<Hsla>,
    window: &mut Window,
) {
    let Some(mut ground) = plate(drawn, ink, focused) else {
        return;
    };
    let accent =
        (drawn.cursor && focused) || (ink.high_contrast && (drawn.cursor || drawn.selected));
    if accent || (drawn.cursor && drawn.selected) {
        let mut color = if accent {
            ink.accent_frame
        } else {
            ink.muted_frame
        };
        if let Some(plane) = plane {
            (ground, color) = Selection::stroke(plane, ground, color);
        }
        window.paint_quad(fill(frame, ground));
        let mut edge = outline(frame, color, BorderStyle::Solid);
        if ink.high_contrast && drawn.cursor && drawn.selected {
            edge.border_widths = px(2.).into();
        }
        window.paint_quad(edge);
    } else {
        window.paint_quad(fill(frame, ground));
    }
    if drawn.selected && plane.is_some() {
        // Keep the corner mark inside the frame and outside the smallest thumbnail gutter.
        ink.selection
            .square(frame.origin + point(px(5.), px(5.)), 4., window);
    }
}

impl Ink {
    pub fn inherited(style: &TextStyle, theme: Theme) -> Self {
        // The list's roles, as its own tiles draw them: the theme sets the ground, never an inverted literal.
        let base = Palette::inherited(style, theme);
        Self {
            background: base.background,
            foreground: base.foreground,
            muted: base.muted,
            muted_frame: base.muted_frame,
            accent: base.accent,
            accent_frame: base.accent_frame,
            selection: base.selection,
            high_contrast: theme.high_contrast,
            hover_wash: false,
        }
    }

    pub(super) fn name(
        &self,
        row: Option<&flea::protocol::RowFacts>,
        drawn: &super::Drawn,
        window: &Window,
        cx: &gpui::App,
    ) -> Hsla {
        use crate::window::glass::producers;

        if drawn.selected {
            return self.selection.ink;
        }
        let lit = drawn.cursor || drawn.drop.is_some() || (drawn.hovered && self.hover_wash);
        if !lit && row.is_some_and(crate::row::is_hidden_row) {
            producers::listing_hidden_name(self.muted, self.background, window, cx)
        } else {
            producers::text_ink(self.foreground, window, cx)
        }
    }

    /// The window's roles and Settings > View > Highlight on hover, read once per frame in prepaint.
    pub(super) fn for_window(window: &Window, cx: &gpui::App, fill: Option<Hsla>) -> Self {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let mut ink = Self::inherited(&window.text_style(), theme);
        ink.hover_wash = crate::list::hover_wash::HoverWash::on(cx);
        if let Some(fill) = fill {
            ink.selection.fill = fill;
        }
        ink.selection = ink.selection.for_window(ink.background, window, cx);
        ink
    }
}
