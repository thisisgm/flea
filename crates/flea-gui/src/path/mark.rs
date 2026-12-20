//! The toolbar's drawn marks: the SVG glyph, the focused ink and the press tween.
use super::chrome::Frame;
use crate::g2::settings_pages::cover::Cover;
use gpui::{canvas, div, prelude::*, px, Div};
use std::{cell::RefCell, rc::Rc, time::Instant};

/// ui/js/Buttons.js:21 and :22: a pressed chrome mark scales to 0.96 over 150 ms, OutCubic (ui/ChromeButton.qml:50-59).
const PRESS_SCALE: f32 = 0.96;
const PRESS_MS: f32 = 150.;

/// The width paint_svg draws in device pixels: gpui's own edge snap, then the transform's scale.
#[cfg(test)]
fn drawn_width(window: &gpui::Window, bounds: gpui::Bounds<gpui::Pixels>, scale: f32) -> f32 {
    f32::from(window.pixel_snap(bounds.right()) - window.pixel_snap(bounds.left()))
        * window.scale_factor()
        * scale
}

/// ui/ChromeButton.qml:85-87: a focused, live mark lifts to the foreground, the same ink as its ring.
pub fn mark_ink(
    enabled: bool,
    focused: bool,
    resting: gpui::Hsla,
    foreground: gpui::Hsla,
) -> gpui::Hsla {
    if enabled && focused {
        foreground
    } else {
        resting
    }
}

/// ChromeModes.qml and ChromeButton.qml: current foreground, other modes muted frame, unavailable at reduced strength.
pub fn resting_ink(enabled: bool, current: bool, palette: &crate::list::Palette) -> gpui::Hsla {
    if enabled {
        palette.mark(current)
    } else {
        palette.controls.off.opacity(0.72)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub down: bool,
    pub since: Instant,
    pub from: f32,
}

/// The mark's scale and whether its bounded, elapsed-time tween still needs frames.
pub fn press_scale(press: Option<Press>, now: Instant, reduced: bool) -> (f32, bool) {
    if reduced {
        return (1., false);
    }
    let Some(Press { down, since, from }) = press else {
        return (1., false);
    };
    let target = if down { PRESS_SCALE } else { 1. };
    let t = (now.saturating_duration_since(since).as_secs_f32() * 1000. / PRESS_MS).min(1.);
    let eased = 1. - (1. - t).powi(3);
    (from + (target - from) * eased, from != target && t < 1.)
}

/// ui/ChromeModes.qml: a hairline one pixel shorter than the mark.
pub fn divider(ink: gpui::Hsla, mark: f32, cover: Cover) -> Div {
    div().w(px(1.)).h(px(mark - 1.)).flex_none().child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if !cover.hides(bounds) {
                    window.paint_quad(gpui::fill(bounds, ink));
                }
            },
        )
        .size_full(),
    )
}

/// Theme.chromeMarkSize at text size 14.
pub const MARK: f32 = 16.;
/// Theme.chromeMarkSize at Omarchy's default text size 12.
const OMARCHY_MARK: f32 = 14.;

pub fn mark(name: &str, ink: gpui::Hsla, frame: Rc<RefCell<Frame>>, index: usize) -> Div {
    mark_sized(name, MARK, ink, frame, index)
}

/// The SVG key and data a chrome mark draws at `side`, the toolbar's own before the shared glyph set.
pub(crate) fn own_svg(name: &str, side: f32) -> Option<(gpui::SharedString, &'static [u8])> {
    match name {
        // Align the thin toolbar strokes with whole pixel edges at the default size.
        "list" if side == MARK => Some(("flea-chrome:list-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path d="M1 3h2v2H1zM5 3h10v2H5zM1 7h2v2H1zM5 7h10v2H5zM1 11h2v2H1zM5 11h10v2H5z"/></svg>"#.as_slice())),
        "columns" if side == MARK => Some(("flea-chrome:columns-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M1 1h14v14H1zM3 3h2v10H3zM6 3h4v10H6zM11 3h2v10h-2z"/></svg>"#.as_slice())),
        // The preview toggle: a framed window whose right pane fills while the preview is open.
        "preview-off" if side == MARK => Some(("flea-chrome:preview-off-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M1 1h14v14H1zM3 3h6v10H3zM10 3h3v10h-3z"/></svg>"#.as_slice())),
        "preview-on" if side == MARK => Some(("flea-chrome:preview-on-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M1 1h14v14H1zM3 3h6v10H3z"/></svg>"#.as_slice())),
        "preview-off" if side == OMARCHY_MARK => Some(("flea-chrome:preview-off-14".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="currentColor"><path fill-rule="evenodd" d="M1 1h12v12H1zM2 2h6v10H2zM9 2h3v10H9z"/></svg>"#.as_slice())),
        "preview-on" if side == OMARCHY_MARK => Some(("flea-chrome:preview-on-14".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="currentColor"><path fill-rule="evenodd" d="M1 1h12v12H1zM2 2h6v10H2z"/></svg>"#.as_slice())),
        "preview-off" => Some(("flea-chrome:preview-off".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" d="M2 2h20v20H2zM4 4h10v16H4zM16 4h4v16h-4z"/></svg>"#.as_slice())),
        "preview-on" => Some(("flea-chrome:preview-on".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" d="M2 2h20v20H2zM4 4h10v16H4z"/></svg>"#.as_slice())),
        "arrow-left" => Some(("flea-chrome:arrow-left".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M19 12H5 M12 19l-7-7 7-7"/></svg>"#.as_slice())),
        "filter" => Some(("flea-chrome:filter".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M3 4h18l-7 8v7l-4 2v-9z"/></svg>"#.as_slice())),
        _ => crate::g2::settings_pages::glyphs::svg(name),
    }
}

pub fn mark_sized(
    name: &str,
    side: f32,
    ink: gpui::Hsla,
    frame: Rc<RefCell<Frame>>,
    index: usize,
) -> Div {
    let own = own_svg(name, side);
    let slot = div().size(px(side)).flex_none();
    let Some((key, data)) = own else { return slot };
    let back = name == "arrow-left";
    slot.child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                if frame.borrow().cover.hides(bounds) {
                    #[cfg(test)]
                    {
                        frame.borrow_mut().controls[index].mark_bounds = None;
                    }
                    return;
                }
                let (scale, moving) = press_scale(
                    frame.borrow().controls[index].press,
                    cx.background_executor().now(),
                    cx.reduce_motion(),
                );
                if moving {
                    window.request_animation_frame();
                }
                // paint_svg snaps bounds to whole device pixels, so the press scales the sprite instead (EY-486).
                let factor = window.scale_factor();
                let centre = bounds.center();
                let transform = gpui::TransformationMatrix::unit()
                    .translate(centre.scale(factor))
                    .scale(gpui::size(scale, scale))
                    .translate(centre.scale(-factor));
                #[cfg(test)]
                {
                    let size = gpui::size(bounds.size.width * scale, bounds.size.height * scale);
                    let mut frame = frame.borrow_mut();
                    frame.controls[index].mark_bounds = Some(gpui::Bounds::new(
                        centre - gpui::point(size.width / 2., size.height / 2.),
                        size,
                    ));
                    frame.controls[index].mark_ink = Some(ink);
                    frame.controls[index].mark_drawn =
                        Some(drawn_width(window, bounds, transform.rotation_scale[0][0]));
                }
                let (key, data) = match back && window.layout_mirrored() {
                    true => (
                        crate::locale_geometry::ARROW_RIGHT.0.into(),
                        crate::locale_geometry::ARROW_RIGHT.1,
                    ),
                    false => (key.clone(), data),
                };
                let _ = window.paint_svg(bounds, key, Some(data), transform, ink, cx);
            },
        )
        .size_full(),
    )
}

#[cfg(test)]
#[path = "mark_tests.rs"]
mod tests;
