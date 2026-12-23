//! Shared seek, volume and layer geometry. Keep the handle visible at both ends.
use gpui::{fill, point, px, size, Bounds, Hsla, Pixels, Window};

fn positions(width: f32, share: f32, handle: f32) -> (f32, f32) {
    let played = (width * share.clamp(0., 1.)).round().min(width);
    (
        played,
        (played - handle / 2.).clamp(0., (width - handle).max(0.)),
    )
}

/// `inked_on` is the opaque color the track contrasts with; it is the ground itself unless that is translucent.
pub(crate) fn paint_slider(
    span: Bounds<Pixels>,
    share: f32,
    thickness: f32,
    handle: f32,
    (ground, inked_on): (Hsla, Hsla),
    accent: Hsla,
    window: &mut Window,
) {
    let (rest, ink) = crate::palette::controls::track(inked_on, accent);
    paint_slider_parts(
        span,
        share,
        thickness,
        handle,
        ground,
        [rest, ink, ink],
        window,
    );
}

pub(crate) fn paint_slider_parts(
    span: Bounds<Pixels>,
    share: f32,
    thickness: f32,
    handle: f32,
    ground: Hsla,
    [rest, ink, thumb]: [Hsla; 3],
    window: &mut Window,
) {
    let (played, offset) = positions(span.size.width.into(), share, handle);
    let top = window.pixel_snap(span.origin.y + (span.size.height - px(thickness)) / 2.);
    let part = |from: f32, to: f32| {
        Bounds::new(
            point(span.left() + px(from), top),
            size(px((to - from).max(0.)), px(thickness)),
        )
    };
    let end = f32::from(span.size.width);
    if ground.a < 1. {
        // A translucent ground cannot hide the track again, so the gap around the handle is left undrawn.
        window.paint_quad(fill(part(offset + handle + 1., end), rest));
        window.paint_quad(fill(part(0., offset - 1.), ink));
    } else {
        window.paint_quad(fill(part(0., end), rest));
        window.paint_quad(fill(part(0., played), ink));
    }
    let mark = Bounds::new(
        point(
            span.left() + px(offset),
            top - px((handle - thickness) / 2.),
        ),
        size(px(handle), px(handle)),
    );
    if ground.a == 1. {
        window.paint_quad(fill(mark.dilate(px(1.)), ground));
    }
    window.paint_quad(fill(mark, thumb));
}

#[test]
fn media_and_model_handles_stay_inside_both_endpoints() {
    for handle in [6., flea::ui_logic_media_preview::strip::handle(13.)] {
        assert_eq!(positions(120., 0., handle), (0., 0.));
        assert_eq!(positions(120., 0.5, handle), (60., 60. - handle / 2.));
        assert_eq!(positions(120., 1., handle), (120., 120. - handle));
    }
}
