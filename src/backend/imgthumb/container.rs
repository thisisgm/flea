use super::{audio_art, decode, psd, zip_thumb, Codecs, DecodeError, ImageFormat};
use decode::DecodedThumb;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;

pub(super) const MAX_ART: usize = 16 * 1024 * 1024;

pub(super) struct Input<R> {
    reader: R,
    pub(super) len: u64,
    failed: bool,
}

impl<R: Read + Seek> Input<R> {
    pub(super) fn new(mut reader: R) -> io::Result<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        Ok(Self { reader, len, failed: false })
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Option<()> {
        if offset.checked_add(buf.len() as u64)? > self.len {
            return None;
        }
        match self.reader.seek(SeekFrom::Start(offset)).and_then(|_| self.reader.read_exact(buf)) {
            Ok(()) => Some(()),
            Err(err) => {
                self.failed |= err.kind() != io::ErrorKind::UnexpectedEof;
                None
            }
        }
    }

    pub(super) fn array<const N: usize>(&mut self, offset: u64) -> Option<[u8; N]> {
        let mut buf = [0; N];
        self.read_at(offset, &mut buf)?;
        Some(buf)
    }

    pub(super) fn bytes(&mut self, offset: u64, size: usize, cap: usize) -> Option<Vec<u8>> {
        if size > cap || offset.checked_add(size as u64)? > self.len {
            return None;
        }
        let mut buf = vec![0; size];
        self.read_at(offset, &mut buf)?;
        Some(buf)
    }
}

pub(super) enum JobError {
    Decode(DecodeError),
    NoCodec,
}

impl From<DecodeError> for JobError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

pub(super) fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        [0xff, 0xd8, ..] => Some(ImageFormat::Jpeg),
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
        [b'q', b'o', b'i', b'f', ..] => Some(ImageFormat::Qoi),
        _ => None,
    }
}

pub(super) fn decode(
    codecs: &Codecs,
    size: u32,
    format: ImageFormat,
    zip_kind: zip_thumb::Kind,
) -> Result<DecodedThumb, JobError> {
    // SAFETY: forkjail owns the borrowed input descriptor until the job exits.
    let file = ManuallyDrop::new(unsafe { File::from_raw_fd(super::INPUT_FD) });
    let mut input = Input::new(&*file).map_err(|_| DecodeError::Machine)?;
    let art = match format {
        ImageFormat::ZipThumb => zip_thumb::extract(&mut input, zip_kind),
        ImageFormat::AudioArt => audio_art::extract(&mut input),
        ImageFormat::Psd => psd::extract(&mut input),
        _ => return Err(DecodeError::Refused.into()),
    };
    let art = art.ok_or(if input.failed { DecodeError::Machine } else { DecodeError::Refused })?;
    let inner = sniff(&art).ok_or(DecodeError::Refused)?;
    if (inner == ImageFormat::Jpeg && codecs.jpeg.is_none())
        || (inner == ImageFormat::Webp && codecs.webp.is_none())
    {
        return Err(JobError::NoCodec);
    }
    if inner != ImageFormat::Qoi {
        let (width, height) =
            flea::backend::imagesize::from_header(&art).ok_or(DecodeError::Refused)?;
        if u64::from(width) * u64::from(height) > decode::MAX_EMBEDDED_PIXELS {
            return Err(DecodeError::Refused.into());
        }
    }
    Ok(decode::decode_and_encode(
        codecs,
        &art,
        size,
        inner,
        decode::MAX_EMBEDDED_PIXELS,
    )?)
}
