use super::{cancel_err, cancelled, copy_err, landed, report_landed, At, Progress};
use crate::backend::child::{wait_for_exit, Woke};
use crate::error::FleaError;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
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
    source: &File,
    meta: &Metadata,
    dst: At<'_>,
    progress: &mut Progress<'_>,
) -> Option<Result<(), FleaError>> {
    if !uses_gio(src.named, dst.named) {
        return None;
    }
    // A local alias of an MTP source still shares the FUSE device and must not enter native push.
    let parent = dst.at.parent().expect("MTP file has a parent");
    let outcome = fs::metadata(parent);
    if outcome.as_ref().is_ok_and(|dir| dir.dev() == meta.dev())
        && crate::backend::fsinfo::magic_of(&super::held_path(source))
            == Some(crate::backend::copyread::FUSE_MAGIC)
    {
        return None;
    }
    // A path joined to a held tree descriptor must still reach that same folder by its URI name.
    if dst.at != dst.named && !same_parent(dst, outcome) {
        return Some(Err(copy_err(
            dst.named,
            "the destination folder moved during the copy",
        )));
    }
    Some(copy(source, meta.len(), dst, progress))
}

fn same_parent(dst: At<'_>, held: io::Result<Metadata>) -> bool {
    let Some(named) = dst.named.parent().and_then(|path| fs::metadata(path).ok()) else {
        return false;
    };
    held.is_ok_and(|held| (held.dev(), held.ino()) == (named.dev(), named.ino()))
}

fn copy(
    source: &File,
    len: u64,
    dst: At<'_>,
    progress: &mut Progress<'_>,
) -> Result<(), FleaError> {
    if cancelled(progress) {
        return Err(cancel_err(dst.named));
    }
    let uri = uri::target_uri(dst.named)
        .ok_or_else(|| copy_err(dst.named, "invalid MTP destination path"))?;
    // GVFS opens the source in its own process, so give it the backend's pinned regular-file descriptor.
    let source_path = format!("/proc/{}/fd/{}", std::process::id(), source.as_raw_fd());
    // Only a name known to be absent before upload is eligible for partial handling.
    let vacant = dst
        .at
        .symlink_metadata()
        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    let (mut child, stdout, stderr) =
        start(&source_path, &uri).map_err(|message| copy_err(dst.named, &message))?;
    let failure = match push(&mut child, stdout, stderr, progress) {
        Ok(Push::Occupied) => return Err(copy_err(dst.named, "the destination already exists")),
        Ok(Push::Cancelled) => Some((cancel_err(dst.named), true)),
        Ok(Push::Completed) => landed::await_landed(dst.at, len, progress.cancel)
            .err()
            .map(|e| {
                let discard = matches!(e, landed::Unlanded::Cancelled);
                (e.error("copy", dst.named), discard)
            }),
        Err(message) => Some((copy_err(dst.named, &message), false)),
    };
    if let Some((error, discard)) = failure {
        if vacant {
            finish_partial(dst, progress, discard);
        }
        return Err(error);
    }
    if let Some(writer) = progress.manifest.as_mut() {
        writer.record_stat(dst.at, dst.named);
    }
    report_landed(progress, dst, len, len);
    if let Some(carried) = progress.tree.as_mut() {
        *carried += len;
    }
    Ok(())
}

fn finish_partial(dst: At<'_>, progress: &mut Progress<'_>, discard: bool) {
    let Ok(meta) = dst.at.symlink_metadata() else {
        return;
    };
    if !meta.is_file() {
        return;
    }
    if discard {
        match fs::remove_file(dst.at) {
            Ok(()) => return,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(_) => {}
        }
    }
    if let Some(writer) = progress.manifest.as_mut() {
        writer.record(dst.named, &meta);
    }
    progress.partial = Some(dst.named.to_path_buf());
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
