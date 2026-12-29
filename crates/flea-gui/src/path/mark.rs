//! The toolbar's drawn marks: the SVG glyph, the focused ink and the press state.
use super::chrome::Frame;
use crate::g2::settings_pages::cover::Cover;
use gpui::{canvas, div, prelude::*, px, Div};
use std::{cell::RefCell, rc::Rc};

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
        // The window's own buttons: whole-pixel edges at the default size, the shared two-unit stroke at any other.
        "window-minimize" if side == MARK => Some(("flea-chrome:window-minimize-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M3 10h10v2H3z"/></svg>"#.as_slice())),
        "window-maximize" if side == MARK => Some(("flea-chrome:window-maximize-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M3 3h10v10H3zM5 5h6v6H5z"/></svg>"#.as_slice())),
        "window-restore" if side == MARK => Some(("flea-chrome:window-restore-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M2 5h9v9H2zM4 7h5v5H4zM5 2h9v9h-2V4H5z"/></svg>"#.as_slice())),
        "window-fullscreen" if side == MARK => Some(("flea-chrome:window-fullscreen-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M2 2h5v2H4v3H2zM9 2h5v5h-2V4H9zM2 9h2v3h3v2H2zM12 9h2v5H9v-2h3z"/></svg>"#.as_slice())),
        "window-unfullscreen" if side == MARK => Some(("flea-chrome:window-unfullscreen-16".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor"><path fill-rule="evenodd" d="M5 2h2v5H2V5h3zM9 2h2v3h3v2H9zM2 9h5v5H5v-3H2zM9 9h5v2h-3v3H9z"/></svg>"#.as_slice())),
        "window-minimize" => Some(("flea-chrome:window-minimize".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 16h12"/></svg>"#.as_slice())),
        "window-maximize" => Some(("flea-chrome:window-maximize".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M5 5h14v14H5z"/></svg>"#.as_slice())),
        "window-restore" => Some(("flea-chrome:window-restore".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 8h12v12H4z M8 4h12v12"/></svg>"#.as_slice())),
        "window-fullscreen" => Some(("flea-chrome:window-fullscreen".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M4 9V4h5 M15 4h5v5 M20 15v5h-5 M9 20H4v-5"/></svg>"#.as_slice())),
        "window-unfullscreen" => Some(("flea-chrome:window-unfullscreen".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M9 4v5H4 M20 9h-5V4 M15 20v-5h5 M4 15h5v5"/></svg>"#.as_slice())),
        "window-close" => Some(("flea-chrome:window-close".into(), br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M6 6l12 12 M18 6L6 18"/></svg>"#.as_slice())),
        _ => crate::g2::settings_pages::glyphs::svg(name),
    }
}

pub fn mark_sized(
    name: &str,
    side: f32,
    ink: gpui::Hsla,
    frame: Rc<RefCell<Frame>>,
    _index: usize,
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
                        frame.borrow_mut().controls[_index].mark_bounds = None;
                    }
                    return;
                }
                let transform = gpui::TransformationMatrix::unit();
                #[cfg(test)]
                {
                    let mut frame = frame.borrow_mut();
                    frame.controls[_index].mark_bounds = Some(bounds);
                    frame.controls[_index].mark_ink = Some(ink);
                    frame.controls[_index].mark_drawn = Some(drawn_width(window, bounds, 1.));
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
