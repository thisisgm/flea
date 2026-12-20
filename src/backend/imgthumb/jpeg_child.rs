// libjpeg62's fatal callback exits its process. Give embedded JPEGs a child inside the model jail.
use super::{decode::process_bytes, jpeglib, pngio, Codecs, DecodeError, ImageFormat, JpegCodec};
use flea::forkjail::{CHILD_MACHINE, CHILD_OK, CHILD_REFUSED};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub(super) const FLAG: &str = "--embedded-jpeg-worker";

pub(crate) fn process_embedded(
    codecs: &Codecs,
    bytes: &[u8],
    size: u32,
    format: ImageFormat,
) -> Result<Vec<u8>, DecodeError> {
    if !matches!(
        (format, codecs.jpeg),
        (ImageFormat::Jpeg, Some(JpegCodec::Jpeg62(_)))
    ) {
        return process_bytes(codecs, bytes, size, format);
    }
    let mut child = Command::new(executable().map_err(|_| DecodeError::Machine)?)
        .arg(FLAG)
        .arg(size.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| DecodeError::Machine)?;
    // The worker reads through EOF before decoding or writing, so input and output cannot block each other.
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(bytes).is_ok());
    let output = child.wait_with_output().map_err(|_| DecodeError::Machine)?;
    if !sent {
        return Err(DecodeError::Machine);
    }
    match output.status.code() {
        Some(CHILD_OK) if !output.stdout.is_empty() => Ok(output.stdout),
        Some(CHILD_REFUSED) => Err(DecodeError::Refused),
        _ => Err(DecodeError::Machine),
    }
}

#[cfg(not(test))]
fn executable() -> io::Result<PathBuf> {
    std::env::current_exe()
}

#[cfg(test)]
fn executable() -> io::Result<PathBuf> {
    Ok(crate::cargo_artifacts::binary("flea"))
}

pub(super) fn worker(args: &[String]) -> i32 {
    match decode(args) {
        Ok(()) => CHILD_OK,
        Err(DecodeError::Refused) => CHILD_REFUSED,
        Err(DecodeError::Machine) => CHILD_MACHINE,
    }
}

fn decode(args: &[String]) -> Result<(), DecodeError> {
    let [size] = args else {
        return Err(DecodeError::Machine);
    };
    let size = size.parse().map_err(|_| DecodeError::Machine)?;
    let mut bytes = Vec::new();
    io::stdin()
        .take(super::MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| DecodeError::Machine)?;
    let png = pngio::PngLib::load(pngio::SONAME).ok_or(DecodeError::Machine)?;
    let jpeg = jpeglib::JpegLib::load(jpeglib::SONAME).ok_or(DecodeError::Machine)?;
    let codecs = Codecs {
        png,
        jpeg: Some(JpegCodec::Jpeg62(jpeg)),
        webp: None,
        freetype: None,
    };
    let png = process_bytes(&codecs, &bytes, size, ImageFormat::Jpeg)?;
    io::stdout()
        .write_all(&png)
        .map_err(|_| DecodeError::Machine)
}
