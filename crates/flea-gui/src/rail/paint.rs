//! Rail row grounds and marks painted from the monochrome atlas and theme roles.
use super::*;

/// A plate ends on the device pixel where the divider starts, so its wash never shows through it.
pub(super) fn beside_divider(rect: Rect, hairline: f32, window: &Window) -> Bounds<Pixels> {
    let mut ground = box_of(rect);
    let scale = window.scale_factor();
    let right = ((f32::from(ground.right()) - hairline) * scale).round() / scale;
    ground.size.width = px((right - f32::from(ground.left())).max(0.));
    ground
}

pub(super) fn paint_ground(
    row: &LaidRow,
    model: &RowsModel,
    palette: &Palette,
    hairline: f32,
    (hover_wash, keyboard): (bool, bool),
    window: &mut Window,
) {
    if is_cue(model, row.index) {
        paint_cue(row, palette, window);
        return;
    }
    let ground = beside_divider(row.rect, hairline, window);
    let current = model.lit == Some(row.index);
    let cursor = keyboard && model.cursor == Some(row.index) && row.editor.is_none();
    let colors = palette.controls;
    if cursor && model.drop_target.is_none() && !(row.eject && model.mark_focused) {
        crate::controls::paint_cursor(
            ground,
            palette.background,
            colors.fg.opacity(crate::controls::CURSOR),
            colors,
            true,
            model.corner,
            window,
        );
    } else if current || cursor {
        let wash = if cursor {
            colors.fg.opacity(crate::controls::CURSOR)
        } else {
            colors.fg.opacity(crate::controls::ROW_FOCUS)
        };
        crate::controls::paint_plate(ground, wash, model.corner, window);
    } else if hover_wash
        && !model.focus_blocked
        && model.hovered == Some(row.index)
        && !model.menu_open
    {
        window.paint_quad(fill(ground, colors.fg.opacity(crate::list::HOVER)));
    }
}

/// The Dropbox mark's viewBox is 1.18 wide to 1 tall.
const DROPBOX_ASPECT: f32 = 1.18;

/// The box a row's mark draws inside: the icon slot at the row's padding, wider for Dropbox's own mark.
/// Rows with a usage bar align the mark optically with the drive label instead of centring across label+bar.
pub(super) fn mark_slot(row: &LaidRow, metrics: &RailMetrics) -> Bounds<Pixels> {
    let wide = row.glyph == "dropbox";
    let width = metrics.icon * if wide { DROPBOX_ASPECT } else { 1. };
    let y = if row.usage.is_some() {
        row.label_rect.y
            + (row.label_rect.height - metrics.icon) / 2.
            + super::layout::ROW_TEXT_LIFT
    } else {
        row.rect.y + (row.rect.height - metrics.icon) / 2.
    };
    Bounds::new(
        point(px(row.rect.x + metrics.pad), px(y)),
        size(px(width), px(metrics.icon)),
    )
}

pub(super) fn paint_mark(
    row: &LaidRow,
    palette: &Palette,
    _digit: Option<&text::Prepared>,
    metrics: &RailMetrics,
    window: &mut Window,
    cx: &mut App,
) {
    let slot = mark_slot(row, metrics);
    let (x, y) = (f32::from(slot.origin.x), f32::from(slot.origin.y));
    match &row.mark {
        RowMark::Tag(tag) => {
            let box_ = Bounds::new(
                point(
                    px(x + (metrics.icon - metrics.tag) / 2.),
                    px(y + (metrics.icon - metrics.tag) / 2.),
                ),
                size(px(metrics.tag), px(metrics.tag)),
            );
            // GM's tags ruling: always the tag's own solid colour, never the text ink or a digit.
            let mut colour = tag.fill.unwrap_or(palette.tags[tag.index]);
            colour.a = 1.;
            window.paint_quad(fill(box_, colour).corner_radii(px(metrics.tag / 2.)));
        }
        RowMark::Square(square) => {
            use flea::ui_logic_rail_places::rail::Square;
            if *square == Square::None {
                return;
            }
            paint_mount_square(
                *square == Square::On,
                Bounds::new(
                    point(
                        px(x + (metrics.icon - metrics.dot) / 2.),
                        px(y + (metrics.icon - metrics.dot) / 2.),
                    ),
                    size(px(metrics.dot), px(metrics.dot)),
                ),
                window,
                cx,
            );
        }
        RowMark::None => {
            // A plugin's own mark.svg fills the icon square as an alpha mask in the row's ink, as its Settings row does.
            if let Some((key, data)) = &row.owned {
                let _ = window.paint_svg(
                    Bounds::new(
                        point(px(x), px(y)),
                        size(px(metrics.icon), px(metrics.icon)),
                    ),
                    key.clone(),
                    Some(data),
                    TransformationMatrix::unit(),
                    palette.foreground,
                    cx,
                );
            } else if let Some((key, data)) = glyph::svg(row.glyph) {
                let _ = window.paint_svg(
                    slot,
                    key,
                    Some(data),
                    TransformationMatrix::unit(),
                    palette.foreground,
                    cx,
                );
            }
        }
    }
}

/// SidebarRow.qml ejectMark: muted at rest, foreground under the keyboard cursor or the pointer.
pub(super) fn paint_eject(
    row: &LaidRow,
    model: &RowsModel,
    palette: &Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let keyboard = model.focused
        && !model.pointer_focus
        && !model.focus_blocked
        && !model.menu_open
        && window.is_window_active()
        && model.cursor == Some(row.index);
    if let Some(hit) = row.eject_hit().filter(|_| keyboard && model.mark_focused) {
        let tint = palette.controls.focus;
        window.paint_quad(fill(box_of(hit), tint).corner_radii(px(
            crate::controls::control_radius(model.corner, crate::controls::Radius::Small),
        )));
    }
    let ink = if keyboard && model.mark_focused {
        palette.controls.on_accent
    } else if keyboard {
        palette.controls.bright
    } else if model.mark_hovered == Some(row.index) {
        palette.foreground
    } else {
        palette.muted_frame
    };
    let side = row.indicator_rect.height;
    if let Some((key, data)) = super::glyph::svg("eject") {
        let _ = window.paint_svg(
            Bounds::new(
                point(
                    px(row.indicator_rect.x + (row.indicator_rect.width - side) / 2.),
                    px(row.indicator_rect.y),
                ),
                size(px(side), px(side)),
            ),
            key,
            Some(data),
            gpui::TransformationMatrix::unit(),
            ink,
            cx,
        );
    }
}

/// The row a held drag would land on (RailDrop.qml's cue).
pub(super) fn is_cue(model: &RowsModel, index: usize) -> bool {
    model
        .drop_target
        .as_ref()
        .is_some_and(|(target, _)| *target == index)
}

/// The trailing caption's ink: the drop cue's label in foreground, any other detail muted (SidebarRow.qml detailText).
pub(super) fn detail_ink(model: &RowsModel, index: usize, palette: &Palette) -> gpui::Hsla {
    if is_cue(model, index) {
        palette.controls.fg
    } else {
        palette.caption(false)
    }
}

/// drag-cut-move: the drop target takes the cursor's accent wash and edge, one destination lit at a time.
pub(super) fn paint_cue(row: &LaidRow, palette: &Palette, window: &mut Window) {
    window.paint_quad(fill(
        box_of(row.rect),
        palette.accent.opacity(crate::list::CURSOR_WASH),
    ));
    window.paint_quad(fill(
        Bounds::new(
            point(px(row.rect.x), px(row.rect.y)),
            size(px(2.), px(row.rect.height)),
        ),
        palette.controls.focus,
    ));
}

/// Theme.accentEdge, the reorder bar's thickness in hairlines.
pub(super) const ACCENT_EDGE: f32 = 3.;

/// An unavailable rail row retains its geometry and uses the disabled ink.
pub(super) fn ghost(palette: Palette) -> Palette {
    let disabled = palette.controls.disabled_ink;
    Palette {
        foreground: disabled,
        error: disabled,
        error_on_surface: disabled,
        metadata: disabled,
        muted: disabled,
        muted_frame: disabled,
        accent: disabled,
        accent_frame: disabled,
        ..palette
    }
}

/// Both states fill the square: green when mounted, grey when not.
pub(crate) fn paint_mount_square(
    mounted: bool,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let theme = crate::window::glass::producers::chrome_theme(window, cx);
    let [on, off] = crate::palette::mount_inks(&theme);
    window.paint_quad(fill(bounds, if mounted { on } else { off }));
}
