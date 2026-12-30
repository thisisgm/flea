use super::{exif, qoi, scale, Codecs, DecodedImage, ImageFormat, JpegCodec, MAX_INPUT_BYTES, MAX_SIZE};
use std::io::Read;
use std::os::fd::FromRawFd;

// Match the embedded PNG cap in model3dcache.
pub(super) const MAX_EMBEDDED_PIXELS: u64 = 16_777_216;

#[derive(Debug)]
pub(crate) enum DecodeError {
    Refused,
    Machine,
}

pub(super) struct DecodedThumb {
    pub(super) upright: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) channels: usize,
    pub(super) png: Vec<u8>,
}

pub(crate) fn process_bytes(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
) -> Result<Vec<u8>, DecodeError> {
    decode_and_encode(codecs, bytes, size, format, MAX_EMBEDDED_PIXELS).map(|thumb| thumb.png)
}

// Applies EXIF orientation and aspect-preserving downscale before encoding PNG.
pub(super) fn decode_and_encode(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
    max_qoi_pixels: u64,
) -> Result<DecodedThumb, DecodeError> {
    let (decoded, orient) = decode_pixels(codecs, bytes, size, format, max_qoi_pixels, false)?;
    encode_thumb(codecs, decoded, size, orient)
}

pub(super) fn decode_embedded_and_encode(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
    swap_rb: bool,
) -> Result<DecodedThumb, DecodeError> {
    let (mut decoded, orient) =
        decode_pixels(codecs, bytes, size, format, MAX_EMBEDDED_PIXELS, true)?;
    if swap_rb {
        match decoded.channels {
            3 => flea::pixel_simd::swap_rgb_bgr_in_place(&mut decoded.pixels),
            4 => flea::pixel_simd::rgba_to_bgra_in_place(&mut decoded.pixels),
            _ => {}
        }
    }
    encode_thumb(codecs, decoded, size, orient)
}

fn decode_pixels(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
    max_qoi_pixels: u64,
    embedded: bool,
) -> Result<(DecodedImage, u8), DecodeError> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES || size == 0 || size > MAX_SIZE {
        return Err(DecodeError::Refused);
    }
    let (decoded, orient) = match format {
        ImageFormat::Font => (
            codecs.freetype.and_then(|lib| lib.render(bytes)).ok_or(DecodeError::Refused)?,
            1,
        ),
        ImageFormat::Hdr => (super::hdr::decode(bytes).ok_or(DecodeError::Refused)?, 1),
        ImageFormat::Tga => (super::tga::decode(bytes).ok_or(DecodeError::Refused)?, 1),
        ImageFormat::ZipThumb | ImageFormat::AudioArt | ImageFormat::Psd => {
            return Err(DecodeError::Refused);
        }
        ImageFormat::Jpeg => {
            let orient = if embedded {
                exif::jpeg_orientation(bytes, true)
            } else {
                exif::jpeg_metadata(bytes)
            }.ok_or(DecodeError::Refused)?;
            let dec = match codecs.jpeg.ok_or(DecodeError::Machine)? {
                JpegCodec::Turbo(lib) => lib.decode(bytes, size)?,
                JpegCodec::Jpeg62(lib) => lib.decode(bytes, size).ok_or(DecodeError::Refused)?,
            };
            (dec, orient)
        }
        ImageFormat::Png => {
            if !embedded && exif::png_needs_fallback(bytes) {
                return Err(DecodeError::Refused);
            }
            let orient = if embedded { exif::png_orientation(bytes, true).unwrap_or(1) } else { 1 };
            (codecs.png.decode(bytes).ok_or(DecodeError::Refused)?, orient)
        }
        ImageFormat::Webp => {
            if !embedded && exif::webp_needs_fallback(bytes) {
                return Err(DecodeError::Refused);
            }
            let orient = if embedded { exif::webp_orientation(bytes, true).unwrap_or(1) } else { 1 };
            (
                codecs
                    .webp
                    .ok_or(DecodeError::Machine)?
                    .decode(bytes, size)?,
                orient,
            )
        }
        ImageFormat::Qoi => (qoi::decode(bytes, max_qoi_pixels)?, 1),
        ImageFormat::Dxf => {
            let rendered =
                flea::dxf::render_thumbnail(bytes, size).map_err(|_| DecodeError::Refused)?;
            (
                super::DecodedImage {
                    pixels: rendered.pixels,
                    width: rendered.width,
                    height: rendered.height,
                    source_width: rendered.width,
                    source_height: rendered.height,
                    channels: 4,
                },
                1,
            )
        }
    };
    Ok((decoded, orient))
}

fn encode_thumb(
    codecs: &Codecs,
    decoded: DecodedImage,
    size: u32,
    orient: u8,
) -> Result<DecodedThumb, DecodeError> {
    let (tw, th) = scale::fit_box(decoded.source_width, decoded.source_height, size);
    let scaled = scale::downscale(
        decoded.pixels,
        decoded.width,
        decoded.height,
        tw,
        th,
        decoded.channels,
    )
    .ok_or(DecodeError::Refused)?;
    let (upright, width, height) =
        exif::apply_orientation(scaled, tw, th, decoded.channels, orient)
            .ok_or(DecodeError::Refused)?;
    let png = codecs
        .png
        .encode(&upright, width, height, decoded.channels)
        .ok_or(DecodeError::Machine)?;
    Ok(DecodedThumb {
        upright,
        width,
        height,
        channels: decoded.channels,
        png,
    })
}

pub(super) fn read_bounded(
    fd: std::os::fd::RawFd,
    max_bytes: usize,
) -> Result<Vec<u8>, DecodeError> {
    // SAFETY: forkjail placed the job's read-only input file descriptor on INPUT_FD before calling work.
    let file = unsafe { std::fs::File::from_raw_fd(fd) };
    let mut reader = std::mem::ManuallyDrop::new(file);
    let cap = reader
        .metadata()
        .ok()
        .and_then(|m| usize::try_from(m.len()).ok())
        .map_or(0, |n| n.min(max_bytes));
    let mut buf = Vec::with_capacity(cap);
    let mut limited = (&mut *reader).take((max_bytes + 1) as u64);
    limited
        .read_to_end(&mut buf)
        .map_err(|_| DecodeError::Machine)?;
    if buf.is_empty() || buf.len() > max_bytes {
        return Err(DecodeError::Refused);
    }
    Ok(buf)
}
