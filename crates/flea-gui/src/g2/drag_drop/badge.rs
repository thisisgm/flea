//! Crisp Copy/Move/Link indicator pill attached beside the drag visual, reusing the resolved drag verb 1:1.
use super::*;
use crate::{
    controls::{control_radius, Colors, Radius},
    g2::file_clipboard::carry,
    palette::{color, on_ground, opaque_label, Theme},
};
use flea::ui_logic_drag_drop::Verb;
use gpui::{
    canvas, deferred, point, px, quad, size, App, BorderStyle, Bounds, Context, Deferred, Font,
    FontWeight, Hsla, Pixels, Point, ShapedLine, SharedString, Size, Styled, TextAlign, TextRun,
    TransformationMatrix, Window,
};

const PAD_X: f32 = 7.;
const PAD_Y: f32 = 3.;
const GAP: f32 = 4.;
const BORDER: f32 = 1.;
const VIEWPORT_MARGIN: f32 = 4.;
const ABOVE_POINTER_GAP: f32 = 8.;
// Sits below the flock marks (y + 27..46) and filename plate (y + 28..47), aligned to the front mark's left edge.
const BADGE_OFFSET_X: f32 = carry::OFFSET.0;
const BADGE_OFFSET_Y: f32 = carry::OFFSET.1 + carry::GLYPH + 4.;

macro_rules! drag_svg {
    ($d:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d=""#,
            $d,
            r#""/></svg>"#,
        )
        .as_bytes()
    };
}

/// High-contrast surface, border, glyph, and label inks resolved from the active theme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BadgeColors {
    pub(crate) ground: Hsla,
    pub(crate) border: Hsla,
    pub(crate) glyph: Hsla,
    pub(crate) label: Hsla,
}

impl BadgeColors {
    pub(crate) fn resolve(theme: Theme, verb: Verb) -> Self {
        let ground = theme.surface.opacity(1.);
        let border = Colors::for_theme(theme, theme.background, theme.foreground).bezel;
        let label = opaque_label(ground, theme.foreground);
        let surface = color(ground);
        let glyph = match verb {
            Verb::Copy => on_ground(theme.accent, surface, crate::palette::NAME_CONTRAST),
            Verb::Move => label,
            Verb::Link => on_ground(theme.symlink, surface, crate::palette::NAME_CONTRAST),
        };
        Self {
            ground,
            border,
            glyph,
            label,
        }
    }
}

pub(crate) fn verb_label(catalog: &flea::i18n::I18n, verb: Verb) -> String {
    match verb {
        Verb::Copy => catalog.tr("jobs.button.copy"),
        Verb::Move => catalog.tr("jobs.button.move"),
        Verb::Link => catalog.tr("menu.paste_as.link"),
    }
}

pub(crate) fn verb_svg(verb: Verb) -> (SharedString, &'static [u8]) {
    let (key, data) = match verb {
        Verb::Copy => ("flea-drag:copy", drag_svg!("M5 12h14 M12 5v14")),
        Verb::Move => ("flea-drag:move", drag_svg!("M5 12h14 M12 5l7 7-7 7")),
        Verb::Link => ("flea-drag:link", drag_svg!("M7 17L17 7 M8 7h9v9")),
    };
    crate::glyph_cut::styled(key, data)
}

pub(crate) fn place_badge(
    at: Point<Pixels>,
    badge: Size<Pixels>,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let margin = px(VIEWPORT_MARGIN);
    let max_x = (viewport.width - badge.width - margin).max(margin);
    let x = (at.x + px(BADGE_OFFSET_X)).clamp(margin, max_x);
    let below = at.y + px(BADGE_OFFSET_Y);
    let y = if below + badge.height <= viewport.height - margin {
        below
    } else {
        (at.y - badge.height - px(ABOVE_POINTER_GAP)).max(margin)
    };
    point(x, y)
}

struct PreparedBadge {
    bounds: Bounds<Pixels>,
    glyph_side: Pixels,
    line: ShapedLine,
}

fn prepare_badge(
    label: SharedString,
    at: Point<Pixels>,
    colors: BadgeColors,
    font: Font,
    text_size: Pixels,
    window: &mut Window,
) -> PreparedBadge {
    let run = TextRun {
        len: label.len(),
        font,
        color: colors.label,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(label, text_size, &[run], None);
    let glyph_side = (f32::from(text_size) * 0.92).round().max(10.);
    let text_height = f32::from(line.ascent + line.descent).ceil();
    let height = (text_height + 2. * PAD_Y)
        .max(glyph_side + 2. * PAD_Y + 2.)
        .ceil();
    let width = (PAD_X + glyph_side + GAP + f32::from(line.width).ceil() + PAD_X).ceil();
    let badge_size = size(px(width), px(height));
    let raw = place_badge(at, badge_size, window.viewport_size());
    let origin = point(window.pixel_snap(raw.x), window.pixel_snap(raw.y));
    PreparedBadge {
        bounds: Bounds::new(origin, badge_size),
        glyph_side: px(glyph_side),
        line,
    }
}

fn paint_badge(
    verb: Verb,
    colors: BadgeColors,
    corner: f32,
    prepared: PreparedBadge,
    window: &mut Window,
    cx: &mut App,
) {
    let radius = px(control_radius(corner, Radius::Standard));
    window.paint_quad(quad(
        prepared.bounds,
        radius,
        colors.ground,
        px(BORDER),
        colors.border,
        BorderStyle::Solid,
    ));
    let (key, data) = verb_svg(verb);
    let glyph_x = window.pixel_snap(prepared.bounds.left() + px(PAD_X));
    let glyph_y = window.pixel_snap(
        prepared.bounds.top() + (prepared.bounds.size.height - prepared.glyph_side) / 2.,
    );
    let _ = window.paint_svg(
        Bounds::new(
            point(glyph_x, glyph_y),
            size(prepared.glyph_side, prepared.glyph_side),
        ),
        key,
        Some(data),
        TransformationMatrix::unit(),
        colors.glyph,
        cx,
    );
    let text_x =
        window.pixel_snap(prepared.bounds.left() + px(PAD_X) + prepared.glyph_side + px(GAP));
    let _ = prepared.line.paint(
        point(text_x, prepared.bounds.top()),
        prepared.bounds.size.height,
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

impl Shell {
    /// The resolved file-drag verb matching the status bar line 1:1, or None when no Copy/Move/Link applies.
    pub(crate) fn file_drag_verb(&self, window: &Window, cx: &App) -> Option<Verb> {
        if !cx.has_active_drag() {
            return None;
        }
        let key = window_key(window);
        let drags = cx.try_global::<Drags>()?;
        if drags.lift_away(key) {
            return None;
        }
        if let Some(cue) = self.file_cue(window, cx) {
            return Some(cue.verb(window));
        }
        let lift = drags.lifts.get(&key)?;
        let modifiers = window.modifiers();
        if let Some(aim) = drags
            .aims
            .get(&key)
            .filter(|_| !self.jobs_card_at(window.mouse_position(), cx))
        {
            return match &aim.place {
                rail_drop::Place::Trash => Some(Verb::Move),
                rail_drop::Place::Taildrop(_) => None,
                rail_drop::Place::Folder(_) => {
                    if aim.facts.is_none_or(|facts| facts.refused.is_some()) {
                        Some(rail_drop::held_verb(modifiers.control, modifiers.shift))
                    } else {
                        rail_drop::words_verb(aim, lift, modifiers)
                    }
                }
            };
        }
        Some(rail_drop::held_verb(modifiers.control, modifiers.shift))
    }

    /// Recomputes whichever drag cue owns the status bar and badge when modifiers change.
    pub(super) fn refresh_drag_feedback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_active_drag() {
            return;
        }
        if self.file_cue(window, cx).is_some() {
            self.refresh_file_cue(window, cx);
            return;
        }
        let key = window_key(window);
        let (has_aim, has_lift) = cx.try_global::<Drags>().map_or((false, false), |drags| {
            (
                drags.aims.contains_key(&key),
                drags.lifts.contains_key(&key),
            )
        });
        if has_aim {
            self.say_rail_aim(window, cx);
        } else if has_lift {
            self.say_held_drag(window, cx);
        }
    }

    /// The live Copy/Move/Link pill painted beside the pointer during an active file drag, else None.
    pub(super) fn drag_verb_badge(&self, window: &Window, cx: &App) -> Option<Deferred> {
        let verb = self.file_drag_verb(window, cx)?;
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let colors = BadgeColors::resolve(theme, verb);
        let typeface = self.active_typeface();
        let mut font = typeface.font;
        font.weight = FontWeight::MEDIUM;
        let label: SharedString = verb_label(&self.locale.catalog, verb).into();
        let at = window.mouse_position();
        let corner = self.corner;
        let text_size = typeface.caption;
        let pill = canvas(
            move |_, window, _| {
                prepare_badge(label.clone(), at, colors, font.clone(), text_size, window)
            },
            move |_, prepared, window, cx| paint_badge(verb, colors, corner, prepared, window, cx),
        )
        .absolute()
        .size_0();
        Some(deferred(pill))
    }
}

#[cfg(test)]
#[path = "badge_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "badge_xwin_tests.rs"]
mod xwin_tests;
