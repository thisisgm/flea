// A jailed tool's stderr, held to a fixed size however long it runs.
use std::io::Read;

// What a failure sentence is read from: the first lines name the member, the last one the cause.
pub(super) const STDERR_HEAD: usize = 192 * 1024;
pub(super) const STDERR_TAIL: usize = 64 * 1024;

// Reads to EOF whatever the tool writes and keeps only its first and last lines, so a tool that never stops complaining costs a fixed amount.
pub(super) fn read_ends(mut pipe: impl Read) -> String {
    let (mut head, mut tail) = (Vec::new(), std::collections::VecDeque::<u8>::new());
    pipe.by_ref()
        .take(STDERR_HEAD as u64)
        .read_to_end(&mut head)
        .ok();
    let mut chunk = [0; 8192];
    let mut dropped = false;
    loop {
        let read = match pipe.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        tail.extend(&chunk[..read]);
        let over = tail.len().saturating_sub(STDERR_TAIL);
        dropped |= over > 0;
        tail.drain(..over);
    }
    // Both cuts can fall inside a line, and a piece of one is no diagnosis.
    if dropped {
        head.truncate(
            head.iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |at| at + 1),
        );
        let first = tail.iter().position(|b| *b == b'\n').map_or(0, |at| at + 1);
        tail.drain(..first);
    }
    head.extend(tail);
    String::from_utf8_lossy(&head).into_owned()
}
