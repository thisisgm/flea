use super::{cancel_err, cancelled, copy_err, landed, report_landed, At, Progress};
use crate::backend::child::{wait_for_exit, Woke};
use crate::backend::collide::MTP_LEFTOVER;
use crate::error::FleaError;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "mtpuri.rs"]
mod uri;
pub(super) use uri::uses_gio;

const LIMIT: usize = 16 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(25);

enum Push {
    Completed,
    Cancelled,
    Occupied,
}

pub(super) fn try_copy(
    src: At<'_>,
    source: &crate::backend::regfile::RegularFile,
    meta: &Metadata,
    dst: At<'_>,
    progress: &mut Progress<'_>,
) -> Option<Result<(), FleaError>> {
    if !uses_gio(src.named, dst.named) {
        return None;
    }
    let source = source.as_file();
    // A local alias of an MTP source still shares the FUSE device and must not enter native push.
    let parent = dst.at.parent().expect("MTP file has a parent");
    let held = fs::metadata(parent);
    if held.as_ref().is_ok_and(|dir| dir.dev() == meta.dev())
        && crate::backend::fsinfo::magic_of(&super::held_path(source))
            == Some(crate::backend::copyread::FUSE_MAGIC)
    {
        return None;
    }
    Some(copy(source, meta, dst, parent, held, progress))
}

fn parent_error(path: &Path, error: &io::Error) -> FleaError {
    copy_err(
        path,
        &format!("could not check the destination folder: {error}"),
    )
}

fn check_parent(
    path: &Path,
    held: &Metadata,
    current: io::Result<Metadata>,
) -> Result<(), FleaError> {
    let current = current.map_err(|e| parent_error(path, &e))?;
    if (held.dev(), held.ino()) != (current.dev(), current.ino()) {
        return Err(copy_err(
            path,
            "the destination folder moved during the copy",
        ));
    }
    Ok(())
}

fn with_leftover(mut error: FleaError) -> FleaError {
    error.msg = format!("{}{MTP_LEFTOVER}{:?}.", error.msg, error.path);
    error
}

fn with_uncertain_leftover(mut error: FleaError) -> FleaError {
    error
        .msg
        .push_str(". An incomplete copy may remain in the destination folder or the moved folder.");
    error
}

fn copy(
    source: &File,
    before: &Metadata,
    dst: At<'_>,
    parent: &Path,
    held: io::Result<Metadata>,
    progress: &mut Progress<'_>,
) -> Result<(), FleaError> {
    if cancelled(progress) {
        return Err(cancel_err(dst.named));
    }
    let uri = uri::target_uri(dst.named)
        .ok_or_else(|| copy_err(dst.named, "invalid MTP destination path"))?;
    let held = held.map_err(|e| parent_error(dst.named, &e))?;
    let named = crate::backend::opsreq::destdir::spelled(dst.named);
    let named_parent = named.parent().expect("MTP file has a named parent");
    // GVFS MTP takes a URI, so check its parent before and after GIO and confirm landing through the held tree path.
    check_parent(dst.named, &held, fs::metadata(named_parent))?;
    // GVFS opens the source in its own process, so give it the backend's pinned regular-file descriptor.
    let source_path = format!("/proc/{}/fd/{}", std::process::id(), source.as_raw_fd());
    let (mut child, stdout, stderr) =
        start(&source_path, &uri).map_err(|message| copy_err(dst.named, &message))?;
    // A failed or cancelled GIO upload cannot prove ownership of the target name, so leave it alone.
    match push(&mut child, stdout, stderr, progress)
        .map_err(|msg| with_leftover(copy_err(dst.named, &msg)))?
    {
        Push::Occupied => return Err(copy_err(dst.named, "the destination already exists")),
        Push::Cancelled => return Err(with_leftover(cancel_err(dst.named))),
        Push::Completed => {}
    }
    check_parent(dst.named, &held, fs::metadata(parent)).map_err(with_uncertain_leftover)?;
    check_parent(dst.named, &held, fs::metadata(named_parent)).map_err(with_uncertain_leftover)?;
    let after = source.metadata().map_err(|e| {
        with_leftover(copy_err(
            dst.named,
            &format!("could not recheck the source file: {e}"),
        ))
    })?;
    let shape = |m: &Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if shape(before) != shape(&after) {
        return Err(with_leftover(copy_err(
            dst.named,
            "the source file changed during copy",
        )));
    }
    let len = before.len();
    landed::await_landed(dst.at, len, progress.cancel)
        .map_err(|e| with_leftover(e.error("copy", dst.named)))?;
    if let Some(writer) = progress.manifest.as_mut() {
        writer.record_stat(dst.at, dst.named);
    }
    report_landed(progress, dst, len, len);
    if let Some(carried) = progress.tree.as_mut() {
        *carried += len;
    }
    Ok(())
}

fn start(source: &str, uri: &str) -> Result<(Child, UnixStream, UnixStream), String> {
    let (stdout, out) = capture().map_err(|e| format!("could not capture gio output: {e}"))?;
    let (stderr, err) = capture().map_err(|e| format!("could not capture gio errors: {e}"))?;
    // With stdin closed, --interactive prevents clobbering but an overwrite prompt still exits zero.
    let child = Command::new("gio")
        .args([
            "copy",
            "--no-target-directory",
            "--interactive",
            "--",
            source,
            uri,
        ])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
        .map_err(|e| format!("could not start gio for MTP copy: {e}"))?;
    Ok((child, stdout, stderr))
}

fn push(
    child: &mut Child,
    mut stdout: UnixStream,
    mut stderr: UnixStream,
    progress: &Progress<'_>,
) -> Result<Push, String> {
    let mut prompt = Vec::new();
    let mut diagnostic = Vec::new();
    let status = loop {
        if let Err(e) =
            drain(&mut stdout, &mut prompt).and_then(|()| drain(&mut stderr, &mut diagnostic))
        {
            stop(child);
            return Err(format!("could not read gio output: {e}"));
        }
        if cancelled(progress) {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    stop(child);
                    return Ok(Push::Cancelled);
                }
                Err(e) => {
                    stop(child);
                    return Err(format!("could not wait for gio: {e}"));
                }
            }
        }
        match wait_for_exit(child, Instant::now() + POLL_INTERVAL) {
            Woke::Deadline => {}
            Woke::Exited => {
                break child
                    .wait()
                    .map_err(|e| format!("could not wait for gio: {e}"))?
            }
            Woke::Failed(e) => {
                stop(child);
                return Err(format!("could not wait for gio: {e}"));
            }
        }
    };
    drain(&mut stdout, &mut prompt)
        .and_then(|()| drain(&mut stderr, &mut diagnostic))
        .map_err(|e| format!("could not read gio output: {e}"))?;
    if !status.success() {
        let text = String::from_utf8_lossy(&diagnostic);
        let detail = text.trim();
        return Err(if detail.is_empty() {
            format!("gio copy failed ({status})")
        } else {
            detail.to_string()
        });
    }
    if !prompt.is_empty() {
        return Ok(Push::Occupied);
    }
    Ok(Push::Completed)
}

fn capture() -> io::Result<(UnixStream, Stdio)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    Ok((reader, Stdio::from(OwnedFd::from(writer))))
}

fn drain(stream: &mut UnixStream, output: &mut Vec<u8>) -> io::Result<()> {
    let mut buffer = [0; LIMIT];
    match stream.read(&mut buffer) {
        Ok(count) => output.extend_from_slice(&buffer[..count.min(LIMIT - output.len())]),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    crate::backend::jailreap::reap_or_hand_off(child);
}

#[cfg(test)]
#[path = "mtpcopy_tests.rs"]
mod tests;
