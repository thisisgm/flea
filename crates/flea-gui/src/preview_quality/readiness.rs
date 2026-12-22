//! Full-quality timing waits for the raster actually requested by the mounted surface.
use crate::g2::{doc_preview::surface::Surface, media_preview::player::MediaPlayer};

pub(crate) fn pdf_ready(surface: &Surface) -> bool {
    if surface.sizes.is_empty() || surface.render_width == 0 {
        return false;
    }
    let (first, last) = if surface.continuous {
        (
            surface.layout.page_at(surface.view_top),
            surface
                .layout
                .page_at((surface.view_top + surface.view_height - 0.001).max(surface.view_top)),
        )
    } else {
        (surface.page, surface.page)
    };
    (first..=last).all(|page| surface.cache.exact(page, surface.render_width).is_some())
}

pub(crate) fn resize_answered(player: &MediaPlayer, got: (u32, u32)) -> bool {
    match (player.source_size, player.subject.as_ref(), player.resizing) {
        (Some((w, h)), Some(s), _) => {
            flea::ui_logic_media_preview::picture::decode_size(w, h, s.box_w, s.box_h) == got
        }
        (None, _, Some(prior)) => prior != Some(got),
        _ => true,
    }
}

pub(crate) fn media_ready(player: &MediaPlayer) -> bool {
    let Some(subject) = &player.subject else {
        return false;
    };
    if !subject.video {
        return true;
    }
    let Some(image) = &player.frame else {
        return false;
    };
    let size = image.size(0);
    let got = (size.width.0 as u32, size.height.0 as u32);
    if let Some((sw, sh)) = player.source_size {
        return flea::ui_logic_media_preview::picture::decode_size(
            sw,
            sh,
            subject.box_w,
            subject.box_h,
        ) == got;
    }
    player.resizing.is_none()
        && flea::ui_logic_media_preview::picture::decode_size(
            got.0,
            got.1,
            subject.box_w,
            subject.box_h,
        ) == got
}

/// The shown page's raster in device pixels, and whether that exact raster has landed.
pub(crate) fn pdf_target(surface: &Surface) -> Option<((u32, u32), bool)> {
    let points = *surface.sizes.get(surface.page)?;
    let size = crate::g2::doc_preview::poppler::raster_size(points, surface.render_width)?;
    Some((size, pdf_ready(surface)))
}

/// The size a video's decoder is asked for, and whether the shown frame is that size; None for audio.
pub(crate) fn media_target(player: &MediaPlayer) -> Option<((u32, u32), bool)> {
    let subject = player.subject.as_ref().filter(|subject| subject.video)?;
    let shown = player
        .frame
        .as_ref()
        .filter(|_| player.frame_generation == player.generation());
    let got = shown.map(|image| {
        let size = image.size(0);
        (size.width.0 as u32, size.height.0 as u32)
    });
    if let Some((sw, sh)) = player.source_size {
        let target = flea::ui_logic_media_preview::picture::decode_size(
            sw,
            sh,
            subject.box_w,
            subject.box_h,
        );
        return Some((target, got == Some(target)));
    }
    match got {
        Some(got) if player.resizing.is_none() && media_ready(player) => Some((got, true)),
        _ => Some(((subject.box_w, subject.box_h), false)),
    }
}
